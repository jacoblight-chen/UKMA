package com.ukma.plugin.action

import com.intellij.openapi.actionSystem.AnAction
import com.intellij.openapi.actionSystem.AnActionEvent
import com.intellij.openapi.actionSystem.CommonDataKeys
import com.intellij.openapi.project.Project
import com.intellij.notification.NotificationGroupManager
import com.intellij.notification.NotificationType
import com.intellij.openapi.components.service
import com.ukma.plugin.UkmaPluginService

/**
 * IDE action: list and call UKMA tools.
 *
 * The tool window renders the tool list and results; this action posts a
 * notification with the tool count so the wiring is verifiable without the
 * full UI. The count comes from a one-shot `ukma manifest` process — the
 * plugin spawns the embedded `ukma --mcp` gateway itself, so no
 * separately-running server is required.
 */
class UkmaToolsAction : AnAction() {
    override fun actionPerformed(e: AnActionEvent) {
        val project = e.getData(CommonDataKeys.PROJECT) ?: return
        val client = project.service<UkmaPluginService>().client
        if (!client.ping()) {
            notify(project, "UKMA gateway unreachable at ${client.baseUrl}", NotificationType.WARNING)
            return
        }
        val tools = client.toolNames()
        notify(project, "UKMA tools: ${tools.size} registered", NotificationType.INFORMATION)
    }

    private fun notify(project: Project, message: String, type: NotificationType) {
        NotificationGroupManager.getInstance()
            .getNotificationGroup("UKMA")
            .createNotification(message, type)
            .notify(project)
    }
}
