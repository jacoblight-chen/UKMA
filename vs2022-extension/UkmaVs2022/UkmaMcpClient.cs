// Copyright (c) UKMA. Licensed under the Apache License, Version 2.0.
//
// A long-lived `ukma --mcp` child process, speaking the same line-delimited
// JSON-RPC 2.0 protocol every other surface uses (the DSH plugin, the VS Code
// extension, the JetBrains plugin). This is a clean-room design port: the
// protocol shape (initialize once, tools/call per operation, the
// dot->underscore tool-name mapping, the envelope's `status` authority over
// `isError`) is mirrored, not copied.
//
// Honest boundary (the whole reason this is a child process): the code index
// is built IN THIS child (by code.analyze_repository) and persists across
// calls. A per-call spawn would rebuild the index on every command. VS 2022
// does not require a language server, so the extension talks to the MCP stdio
// server directly and renders results in an output pane — there is no LSP
// endpoint to implement (UKMA exposes no LSP surface; that is the design
// difference, not a gap).

using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Threading;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;

namespace UkmaVs2022
{
    /// <summary>
    /// One long-lived `ukma --mcp` child per project directory. Call
    /// <see cref="EnsureStartedAsync"/> once, then <see cref="ToolsCall"/> per
    /// operation. Dispose kills the child.
    /// </summary>
    public sealed class UkmaMcpClient : IDisposable
    {
        private readonly string _project;
        private readonly string _bin;
        private readonly int _initializeTimeoutMs;
        private Process _child;
        private Task _ready;
        private long _nextId;
        private readonly object _pendingLock = new object();
        private readonly Dictionary<long, TaskCompletionSource<JObject>> _pending =
            new Dictionary<long, TaskCompletionSource<JObject>>();
        private bool _closed;

        public UkmaMcpClient(string project, string bin, int initializeTimeoutMs = 60000)
        {
            _project = project;
            _bin = string.IsNullOrEmpty(bin) ? "ukma" : bin;
            _initializeTimeoutMs = initializeTimeoutMs;
        }

        public string Project
        {
            get { return _project; }
        }

        /// <summary>
        /// The `ukma` operation id (dot form) -> MCP tool name (underscore
        /// form). `code.get_read_context` -> `ukma_code_get_read_context_v1`.
        /// </summary>
        public static string ToolNameFor(string operationId)
        {
            if (string.IsNullOrEmpty(operationId))
            {
                throw new ArgumentException("operationId is null or empty", "operationId");
            }
            return "ukma_" + operationId.Replace('.', '_') + "_v1";
        }

        /// <summary>
        /// Resolve the `ukma` binary: an explicit path, else `ukma` on PATH
        /// (Process.Start resolves it), else the conventional per-user install
        /// location.
        /// </summary>
        private string ResolveBinary()
        {
            if (!string.IsNullOrEmpty(_bin) && _bin != "ukma" && File.Exists(_bin))
            {
                return _bin;
            }
            var userInstall = Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.UserProfile),
                ".local", "UKMA", "bin", "ukma.exe");
            if (File.Exists(userInstall))
            {
                return userInstall;
            }
            // `ukma` on PATH (or the explicit name): spawn resolves it, and a
            // clear error is surfaced only when the spawn fails with FileNotFound.
            return _bin;
        }

        /// <summary>
        /// Ensure the child is running and the initialize handshake has
        /// completed. Idempotent.
        /// </summary>
        public Task EnsureStartedAsync()
        {
            if (_ready != null)
            {
                return _ready;
            }
            if (_closed)
            {
                return Task.FromException(new InvalidOperationException("ukma --mcp child is closed"));
            }
            _ready = StartAsync();
            return _ready;
        }

        private async Task StartAsync()
        {
            var startInfo = new ProcessStartInfo
            {
                FileName = ResolveBinary(),
                UseShellExecute = false,
                RedirectStandardInput = true,
                RedirectStandardOutput = true,
                RedirectStandardError = true,
                CreateNoWindow = true,
            };
            // Quoted, so a project path with spaces survives the child's argv parse.
            startInfo.Arguments = "--mcp --index-cwd " + Quote(_project);
            try
            {
                _child = Process.Start(startInfo);
            }
            catch (Exception e)
            {
                _ready = null;
                throw new InvalidOperationException(
                    "ukma: cannot spawn ukma --mcp: " + e.Message +
                    " (install once: irm https://raw.githubusercontent.com/jacoblight-chen/UKMA/main/scripts/install.ps1 | iex)",
                    e);
            }
            if (_child == null)
            {
                _ready = null;
                throw new InvalidOperationException("ukma: cannot spawn ukma --mcp (no process started)");
            }
            _child.OutputDataReceived += OnOutputLine;
            _child.ErrorDataReceived += OnErrorLine;
            _child.BeginOutputReadLine();
            _child.BeginErrorReadLine();
            _child.Exited += OnChildExited;
            // The initialize handshake: the child must answer before any tools/call.
            await RequestAsync("initialize", new JObject(), _initializeTimeoutMs);
        }

        private void OnChildExited(object sender, EventArgs e)
        {
            int code;
            try { code = _child.ExitCode; }
            catch { code = -1; }
            FailAll(new InvalidOperationException("ukma --mcp exited " + code));
        }

        private void OnOutputLine(object sender, DataReceivedEventArgs e)
        {
            if (e.Data == null)
            {
                return;
            }
            HandleLine(e.Data);
        }

        private void OnErrorLine(object sender, DataReceivedEventArgs e)
        {
            // Diagnostics only: the server writes protocol responses to stdout;
            // stderr is for the operator's log. Folded into the output pane by the
            // caller via the Diagnostics event, if wired.
            if (e.Data != null)
            {
                OnDiagnostic?.Invoke(this, e.Data);
            }
        }

        /// <summary>Raised for a server stderr diagnostic line (informational).</summary>
        public event EventHandler<string> OnDiagnostic;

        private void HandleLine(string line)
        {
            line = line.Trim();
            if (line.Length == 0)
            {
                return;
            }
            JObject parsed;
            try
            {
                parsed = JObject.Parse(line);
            }
            catch
            {
                // A malformed line is not a response to a pending id.
                return;
            }
            var idToken = parsed["id"];
            if (idToken == null)
            {
                return;
            }
            long id;
            try
            {
                id = idToken.Value<long>();
            }
            catch
            {
                return;
            }
            TaskCompletionSource<JObject> entry;
            lock (_pendingLock)
            {
                if (!_pending.TryGetValue(id, out entry))
                {
                    return;
                }
                _pending.Remove(id);
            }
            var error = parsed["error"];
            if (error != null)
            {
                var code = error["code"] != null ? error["code"].Value<string>() : "-";
                var message = error["message"] != null ? error["message"].Value<string>() : "unknown";
                entry.TrySetException(new InvalidOperationException(
                    "mcp error " + code + ": " + message));
            }
            else
            {
                entry.TrySetResult(parsed["result"] as JObject);
            }
        }

        private async Task<JObject> RequestAsync(string method, JObject parameters, int timeoutMs)
        {
            if (_closed)
            {
                throw new InvalidOperationException("ukma --mcp child is closed");
            }
            var id = Interlocked.Increment(ref _nextId);
            var tcs = new TaskCompletionSource<JObject>(TaskCreationOptions.RunContinuationsAsynchronously);
            using (var cts = new CancellationTokenSource(timeoutMs))
            {
                var timer = cts.Token.Register(() =>
                {
                    lock (_pendingLock)
                    {
                        TaskCompletionSource<JObject> stale;
                        if (_pending.TryGetValue(id, out stale))
                        {
                            _pending.Remove(id);
                            stale.TrySetException(new TimeoutException(
                                "mcp " + method + " timed out after " + timeoutMs + "ms"));
                        }
                    }
                });
                lock (_pendingLock)
                {
                    _pending[id] = tcs;
                }
                var message = JObject
                    .FromObject(new
                    {
                        jsonrpc = "2.0",
                        id,
                        method,
                        parameters
                    })
                    .ToString(
                        Newtonsoft.Json.Formatting.None);
                try
                {
                    _child.StandardInput.WriteLine(message);
                    _child.StandardInput.Flush();
                }
                catch (Exception e)
                {
                    lock (_pendingLock) { _pending.Remove(id); }
                    throw new InvalidOperationException(
                        "ukma: cannot write to ukma --mcp stdin: " + e.Message, e);
                }
                var result = await Task.WhenAny(tcs.Task, Task.Delay(Timeout.Infinite, cts.Token));
                cts.Dispose();
                if (result != tcs.Task)
                {
                    // The timeout path already set the exception.
                    return await tcs.Task;
                }
                return await tcs.Task;
            }
        }

        /// <summary>
        /// One tools/call. Returns the response text (the pretty-printed JSON
        /// body of the gateway envelope). Surfaces a failed operation as a
        /// thrown <see cref="InvalidOperationException"/> whose message is the
        /// gateway's own text.
        /// </summary>
        public async Task<string> ToolsCall(string toolName, JObject arguments, int timeoutMs = 120000)
        {
            await EnsureStartedAsync();
            var result = await RequestAsync(
                "tools/call",
                new JObject
                {
                    ["name"] = toolName,
                    ["arguments"] = arguments ?? new JObject()
                },
                timeoutMs);
            var content = result["content"] as JArray;
            var parts = new List<string>();
            if (content != null)
            {
                foreach (var block in content)
                {
                    if (block != null
                        && block["type"] != null
                        && block["type"].Value<string>() == "text"
                        && block["text"] != null)
                    {
                        parts.Add(block["text"].Value<string>());
                    }
                }
            }
            var text = string.Join("\n", parts);
            var isError = result["isError"] != null && result["isError"].Value<bool>();
            if (isError)
            {
                // A tool-level failure: the message is `<CODE>: <message>`.
                throw new InvalidOperationException(
                    text.Length > 0 ? text : "ukma tool call failed");
            }
            // W-3.14: the success path always carries the envelope as a JSON
            // object; anything else on the success path is a shaped failure
            // (`<CODE>: <message> — guidance`, plain text) and must surface as
            // a tool failure so the operator reads the remedy.
            var trimmed = text.Trim();
            if (!trimmed.StartsWith("{", StringComparison.Ordinal))
            {
                throw new InvalidOperationException(
                    text.Length > 0 ? text : "ukma tool call failed");
            }
            JObject envelope;
            try
            {
                envelope = JObject.Parse(trimmed);
            }
            catch
            {
                return text; // malformed envelope: hand the raw text to the operator
            }
            var status = envelope["status"] != null ? envelope["status"].Value<string>() : null;
            if (status == "error")
            {
                throw new InvalidOperationException(text);
            }
            return text;
        }

        private void FailAll(Exception error)
        {
            _closed = true;
            lock (_pendingLock)
            {
                foreach (var entry in _pending.Values)
                {
                    entry.TrySetException(error);
                }
                _pending.Clear();
            }
        }

        private static string Quote(string s)
        {
            return "\"" + (s ?? string.Empty).Replace("\"", "\\\"") + "\"";
        }

        public void Dispose()
        {
            if (_child == null)
            {
                return;
            }
            try { _child.Kill(); }
            catch { /* already gone */ }
            try { _child.Dispose(); }
            catch { /* already gone */ }
            _child = null;
        }
    }
}
