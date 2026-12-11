package com.ukma.plugin

import com.intellij.openapi.components.service
import com.intellij.openapi.diagnostic.Logger
import com.intellij.openapi.project.Project
import com.intellij.openapi.startup.StartupActivity
import java.util.concurrent.TimeUnit

/**
 * UKMA JetBrains plugin — startup activity (registered via `postStartupActivity`).
 *
 * Honest boundary: this is a thin IDE shell. On startup it starts the
 * project-scoped [UkmaPluginService], which spawns the `ukma --mcp` child
 * (Tier 2 auto-index) that serves the gateway on a workspace-derived port —
 * no separately-running `ukma-server` process is required. After a short
 * wait for the child to bind, it logs the gateway's reachability and the
 * tool count.
 */
class UkmaPlugin : StartupActivity {
    private val log = Logger.getInstance(javaClass)

    override fun executeActivity(project: Project) {
        val service = project.service<UkmaPluginService>()
        if (!service.startGateway()) return
        Thread {
            // Give the child a moment to bind its HTTP port.
            TimeUnit.SECONDS.sleep(1)
            val client = service.client
            if (client.ping()) {
                val tools = client.toolNames()
                log.info("ukma: gateway reachable at ${client.baseUrl} — ${tools.size} tools registered")
            } else {
                log.warn("ukma: gateway at ${client.baseUrl} not reachable yet")
            }
        }.start()
    }
}
