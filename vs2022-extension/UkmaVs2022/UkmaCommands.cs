// Copyright (c) UKMA. Licensed under the Apache License, Version 2.0.
//
// The three command bodies: each is one tools/call against a named existing
// operation (no new operation is added). The input is best-effort from the
// active document; the output pane renders the gateway's envelope text, or the
// gateway's own guidance line when the call is refused (the W-3.14 shaped-
// failure class surfaces as a thrown message, which the caller prints).

using System;
using System.Threading.Tasks;
using Newtonsoft.Json.Linq;

namespace UkmaVs2022
{
    /// <summary>
    /// The context the commands build input from: the active document path and
    /// the word under the caret.
    /// </summary>
    public sealed class ActiveContext
    {
        public string FilePath { get; private set; }
        public string Word { get; private set; }

        public ActiveContext(string filePath, string word)
        {
            FilePath = filePath ?? string.Empty;
            Word = (word ?? string.Empty).Trim();
        }
    }

    /// <summary>
    /// The named operations the commands are pinned to (the parity contract).
    /// </summary>
    public static class UkmaCommands
    {
        public const string ExploreOperation = "code.get_read_context";
        public const string MemorySearchOperation = "memory.search";
        public const string StatusOperation = "system.capabilities";

        /// <summary>
        /// `ukma.explore`: read the context for the word under the caret in the
        /// active document.
        /// </summary>
        public static async Task<string> ExploreAsync(
            UkmaMcpClient client, ActiveContext ctx)
        {
            var input = new JObject
            {
                ["path"] = ctx.FilePath,
                ["symbol"] = ctx.Word
            };
            return await client.ToolsCall(
                UkmaMcpClient.ToolNameFor(ExploreOperation), input);
        }

        /// <summary>
        /// `ukma.memory_search`: recall memories matching the word under the
        /// caret (a fixed query when there is no word).
        /// </summary>
        public static async Task<string> MemorySearchAsync(
            UkmaMcpClient client, ActiveContext ctx)
        {
            var query = ctx.Word.Length > 0 ? ctx.Word : "ukma";
            var input = new JObject
            {
                ["query"] = query
            };
            return await client.ToolsCall(
                UkmaMcpClient.ToolNameFor(MemorySearchOperation), input);
        }

        /// <summary>
        /// `ukma.status`: the capabilities probe (no input).
        /// </summary>
        public static async Task<string> StatusAsync(UkmaMcpClient client)
        {
            return await client.ToolsCall(
                UkmaMcpClient.ToolNameFor(StatusOperation), new JObject());
        }
    }
}
