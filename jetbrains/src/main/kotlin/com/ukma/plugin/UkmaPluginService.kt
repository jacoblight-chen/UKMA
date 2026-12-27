package com.ukma.plugin

import com.intellij.openapi.components.Service
import com.intellij.openapi.diagnostic.Logger
import com.intellij.openapi.project.Project
import com.intellij.openapi.Disposable
import com.ukma.plugin.client.UkmaClient
import java.io.BufferedReader
import java.io.InputStreamReader
import java.util.concurrent.atomic.AtomicReference

/**
 * Project-scoped service that owns the spawned `ukma --mcp` child process
 * and the REST client targeting its embedded gateway.
 *
 * Mirrors the VS Code extension: on startup the plugin spawns
 * `ukma --mcp --index-cwd <project root>` (Tier 2 auto-index). The child
 * process serves the full gateway over a port derived from the workspace
 * path, so no separately-running `ukma-server` process is required. The
 * child lives for the lifetime of the project and is destroyed when the
 * project is closed.
 */
@Service(Service.Level.PROJECT)
class UkmaPluginService(private val project: Project) : Disposable {

    private val log = Logger.getInstance(javaClass)
    private val gateway = AtomicReference<Process?>(null)

    /** The client for the embedded gateway (derived port of the project root). */
    val client: UkmaClient by lazy { UkmaClient.forWorkspace(project.basePath) }

    /**
     * Spawns the `ukma --mcp` child if it is not running yet. Returns
     * `true` when the child is running (or was already running).
     */
    fun startGateway(): Boolean {
        if (gateway.get() != null) return true
        val root = project.basePath
        val command = mutableListOf(UkmaClient.binary(), "--mcp")
        if (root != null) {
            command.add("--index-cwd")
            command.add(root)
            // Auto-follow: the CLI re-indexes the tree on change and
            // hot-swaps the new snapshot into the live session, so the index
            // tracks the project without restarting the child (the same
            // posture as the VS Code extension's `ukma.autoFollow`).
            command.add("--watch")
        }
        val process = try {
            ProcessBuilder(command).redirectErrorStream(true).start()
        } catch (error: Exception) {
            log.warn("could not start the `ukma --mcp` child: $error")
            return false
        }
        gateway.set(process)
        Thread(
            Runnable {
                process.inputStream.use { input ->
                    BufferedReader(InputStreamReader(input)).forEachLine { line ->
                        log.info("[ukma] $line")
                    }
                }
            },
        ).apply {
            isDaemon = true
            start()
        }
        log.info("spawned ${command.joinToString(" ")} (root: ${root ?: "."})")
        return true
    }

    /** `true` while the spawned child process is alive. */
    fun isGatewayRunning(): Boolean = gateway.get()?.isAlive ?: false

    override fun dispose() {
        gateway.get()?.destroyForcibly()
    }
}
