// Copyright (c) UKMA. Licensed under the Apache License, Version 2.0.
//
// The VS 2022 extension entry point. Registers three commands (UKMA: Explore /
// Memory Search / Status), each of which runs one named existing operation
// through a long-lived `ukma --mcp` child and prints the gateway's envelope
// to an output pane. There is no LSP: VS 2022 does not require a language
// server, so the extension talks to the MCP stdio server directly.
//
// Honest boundary: the code index is built in the `ukma --mcp` child (by
// code.analyze_repository) and persists across commands — the whole reason the
// child is long-lived rather than a per-command spawn.

using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;
using EnvDTE;
using Microsoft.VisualStudio.Shell;
using Microsoft.VisualStudio.Shell.Interop;
using GuidAttribute = System.Runtime.InteropServices.GuidAttribute;

namespace UkmaVs2022
{
    [PackageRegistration(UseManagedResourcesOnly = true, AllowsBackgroundLoading = true)]
    [GuidAttribute("3f6a9c2e-4b1d-4e8a-9c5f-a1b2c3d4e5f6")]
    [ProvideAutoLoad(Microsoft.VisualStudio.Shell.Interop.UIContextGuids80.SolutionExists,
        PackageAutoLoadFlags.BackgroundLoad)]
    public sealed class UkmaPackage : AsyncPackage
    {
        // The command set (a custom guid so the command ids never collide with
        // the built-ins).
        private static readonly Guid CommandSet =
            new Guid("7b2c4f1a-9d3e-4c5b-8a7f-2e6c4d9b8a01");

        private const int CidExplore = 0x1000;
        private const int CidMemorySearch = 0x1001;
        private const int CidStatus = 0x1002;

        private readonly Dictionary<string, UkmaMcpClient> _clients =
            new Dictionary<string, UkmaMcpClient>();
        private readonly object _clientsLock = new object();

        protected override async Task InitializeAsync(
            CancellationToken cancellationToken,
            IProgress<ServiceProgressData> progress)
        {
            await JoinableTaskFactory.SwitchToMainThreadAsync(cancellationToken);
            RegisterCommands();
            ActivityLog.LogInformation("UKMA",
                "UKMA extension initialized. Commands: UKMA: Explore / Memory Search / Status.");
        }

        private void RegisterCommands()
        {
            // In the VS 2022 SDK (17.x) the service is registered as
            // OleMenuCommandService itself (there is no IMenuCommandService
            // interface in the 17.4 surface).
            var commandService =
                GetService(typeof(OleMenuCommandService)) as OleMenuCommandService;
            if (commandService == null)
            {
                return;
            }
            RegisterOne(commandService, CidExplore, "UKMA: Explore",
                () => RunAsync("explore", (client, ctx) =>
                    UkmaCommands.ExploreAsync(client, ctx)));
            RegisterOne(commandService, CidMemorySearch, "UKMA: Memory Search",
                () => RunAsync("memory_search", (client, ctx) =>
                    UkmaCommands.MemorySearchAsync(client, ctx)));
            RegisterOne(commandService, CidStatus, "UKMA: Status",
                () => RunAsync("status", (client, ctx) =>
                    UkmaCommands.StatusAsync(client)));
        }

        private void RegisterOne(
            OleMenuCommandService commandService, int cid, string title, Func<Task> execute)
        {
            // The 17.4 SDK execute overload takes a System.EventHandler (not
            // an OLE-interop AsyncDelegate) and a
            // System.ComponentModel.Design.CommandID; the title is a ctor
            // parameter in this surface.
            EventHandler handler = (sender, e) =>
            {
                var task = execute();
                // RunAsync surfaces its own errors; observe the task so it
                // never goes unobserved if it faults.
                task.ContinueWith(t => { var _ = t.Exception; });
            };
            var command = new OleMenuCommand(
                handler, new System.ComponentModel.Design.CommandID(CommandSet, cid), title);
            commandService.AddCommand(command);
        }

        private async Task RunAsync(
            string name, Func<UkmaMcpClient, ActiveContext, Task<string>> run)
        {
            string text;
            try
            {
                var project = await GetProjectDirectoryAsync();
                var ctx = await GetActiveContextAsync();
                var client = ClientFor(project);
                text = await run(client, ctx);
            }
            catch (Exception e)
            {
                text = "UKMA " + name + " failed: " + e.Message;
            }
            await ShowInOutputPaneAsync(name, text);
        }

        private UkmaMcpClient ClientFor(string project)
        {
            lock (_clientsLock)
            {
                UkmaMcpClient client;
                if (!_clients.TryGetValue(project, out client))
                {
                    client = new UkmaMcpClient(project, "");
                    _clients[project] = client;
                }
                return client;
            }
        }

        // The full path of the active document through the DTE COM
        // `FileCode` extension. The `EnvDTE8E.FileCode` interface only
        // ships in the VS installation (no NuGet package carries it), so
        // the COM property is read through `dynamic`; a non-file-based
        // active document yields `null`.
        private static string ActiveDocumentPath(DTE dte)
        {
            if (dte == null)
            {
                return null;
            }
            try
            {
                dynamic doc = dte.ActiveDocument;
                return (string)doc.FileCode.FullName;
            }
            catch
            {
                return null;
            }
        }

        private async Task<string> GetProjectDirectoryAsync()
        {
            DTE dte = null;
            try
            {
                dte = (DTE)await GetServiceAsync(typeof(EnvDTE.DTE));
            }
            catch
            {
                // DTE unavailable; fall through to the cwd.
            }
            if (dte != null)
            {
                // 1. The active document's directory (the common case: a C#/C++
                //    file is open).
                var path = ActiveDocumentPath(dte);
                if (!string.IsNullOrEmpty(path) && System.IO.Path.IsPathRooted(path))
                {
                    return System.IO.Path.GetDirectoryName(path);
                }
                // 2. The solution directory.
                var sln = dte.Solution?.FileName;
                if (!string.IsNullOrEmpty(sln))
                {
                    return System.IO.Path.GetDirectoryName(sln);
                }
            }
            // 3. The process cwd.
            return Environment.CurrentDirectory;
        }

        private async Task<ActiveContext> GetActiveContextAsync()
        {
            var file = "";
            var word = "";
            try
            {
                var dte = (DTE)await GetServiceAsync(typeof(EnvDTE.DTE));
                file = ActiveDocumentPath(dte) ?? "";
                var textDoc = dte?.ActiveDocument as TextDocument;
                var sel = textDoc?.Selection as TextSelection;
                if (sel != null)
                {
                    word = sel.Text;
                    // A selection may span multiple words; keep the first token.
                    var idx = word.IndexOfAny(new[] { ' ', '\r', '\n', '\t', '\0' });
                    if (idx >= 0)
                    {
                        word = word.Substring(0, idx);
                    }
                }
            }
            catch
            {
                // No editable document (e.g. a .sln or a non-text file): the
                // commands still run with an empty word.
            }
            return new ActiveContext(file, word);
        }

        private async Task ShowInOutputPaneAsync(string name, string text)
        {
            try
            {
                // The 17.4 JoinableTaskFactory.Run returns void, so marshal
                // with SwitchToMainThreadAsync (awaitable) and then make the
                // interop calls synchronously on the main thread.
                await JoinableTaskFactory.SwitchToMainThreadAsync();
                var window =
                    GetService(typeof(SVsOutputWindow)) as IVsOutputWindow;
                if (window == null)
                {
                    return;
                }
                IVsOutputWindowPane pane;
                var paneGuid = new Guid("9c2e4f1a-7b3d-4c5b-8a7f-b2c3d4e5f6a7");
                // The 17.4 interop CreatePane is (ref Guid, string paneName,
                // int dwFlags, int fClearWithSolution) — no frameName, no
                // cookie out-param; the pane is fetched with GetPane (this
                // surface has no FindPane), and text goes through
                // OutputStringThreadSafe (no OutputStringText on the 17.4
                // pane).
                window.CreatePane(ref paneGuid, "UKMA " + name, 1, 1);
                window.GetPane(ref paneGuid, out pane);
                if (pane != null)
                {
                    pane.Activate();
                    pane.OutputStringThreadSafe(text ?? string.Empty);
                }
            }
            catch
            {
                // The output pane is best-effort: a failure to show it must not
                // mask the command's own result, which is also in the ActivityLog.
                ActivityLog.LogInformation("UKMA", "[" + name + "] " + (text ?? string.Empty));
            }
        }

        protected override void Dispose(bool disposing)
        {
            if (disposing)
            {
                lock (_clientsLock)
                {
                    foreach (var client in _clients.Values)
                    {
                        client.Dispose();
                    }
                    _clients.Clear();
                }
            }
            base.Dispose(disposing);
        }
    }
}
