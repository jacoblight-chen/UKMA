package com.ukma.plugin

import com.intellij.openapi.project.Project
import com.intellij.ui.components.JBLabel
import com.intellij.ui.components.JBTextArea
import com.intellij.ui.content.ContentFactory
import com.intellij.openapi.components.service
import org.json.JSONObject
import javax.swing.BoxLayout
import javax.swing.JButton
import javax.swing.JComboBox
import javax.swing.JPanel
import javax.swing.SwingUtilities
import javax.swing.border.EmptyBorder

/**
 * The UKMA tool window: per-tool result rendering.
 *
 * Shows gateway reachability, the registered `ukma_*` tools grouped by
 * domain, and — for the selected tool — an argument editor (JSON) and a
 * result pane. Selecting a tool and pressing **Run** calls it against the
 * embedded `ukma --mcp` gateway (`POST /api/v1/{domain}/{operation}`) and
 * renders the pretty-printed result (or the error) in the pane.
 *
 * The plugin is a *client*: it carries no analysis / indexing / model logic;
 * this window only lists tools, invokes them, and renders the response.
 */
class UkmaToolWindowFactory : com.intellij.ui.toolWindow.ToolWindowFactory {
    override fun createToolWindowContent(
        project: Project,
        toolWindow: com.intellij.ui.toolWindow.ToolWindow,
    ) {
        val client = project.service<UkmaPluginService>().client
        val status = JBLabel("UKMA: connecting…")
        val toolCombo = JComboBox<Array<String>>()
        val runButton = JButton("Run")
        val argsArea = JBTextArea(5, 40).apply { text = "{}" }
        val resultArea = JBTextArea(12, 40).apply { isEditable = false }

        // `toolCombo` item -> the tool name it represents.
        val toolByName = linkedMapOf<String, String>()
        // `toolCombo` item -> the operation id to call with.
        val opIdByLabel = linkedMapOf<String, String>()

        val panel = JPanel().apply {
            layout = BoxLayout(this, BoxLayout.Y_AXIS)
            border = EmptyBorder(8, 8, 8, 8)
            add(status)
            add(
                JPanel().apply {
                    layout = BoxLayout(this, BoxLayout.X_AXIS)
                    add(JBLabel(" Tool: "))
                    add(toolCombo)
                    add(runButton)
                },
            )
            add(JBLabel(" Arguments (JSON):"))
            add(argsArea)
            add(JBLabel(" Result:"))
            add(resultArea)
        }

        // Populate the tool list (grouped by domain) off the EDT.
        Thread {
            val reachable = client.ping()
            val domains = if (reachable) client.toolDomains() else emptyMap()
            val operationIds = if (reachable) client.toolOperationIds() else emptyMap()
            val labels = mutableListOf<String>()
            for ((domain, tools) in domains.toSortedMap()) {
                for (tool in tools) {
                    val operationId = operationIds[tool] ?: continue
                    val label = "$domain › $tool"
                    labels.add(label)
                    toolByName[label] = tool
                    opIdByLabel[label] = operationId
                }
            }
            SwingUtilities.invokeLater {
                status.text =
                    if (reachable) "UKMA gateway reachable — ${domains.values.sumOf { it.size }} tools"
                    else "UKMA gateway unreachable at ${client.baseUrl}"
                toolCombo.items = labels.toTypedArray()
            }
        }.start()

        // Run the selected tool and render the result in the pane.
        runButton.addActionListener {
            val label = toolCombo.selectedItem as? String ?: return@addActionListener
            val tool = toolByName[label] ?: return@addActionListener
            val operationId = opIdByLabel[label] ?: return@addActionListener
            val argText = argsArea.text.ifBlank { "{}" }
            resultArea.text = "calling $tool …"
            Thread {
                val outcome = runCatching {
                    val args = JSONObject(argText)
                    client.call(operationId, args)
                        ?: "no response (server unreachable or non-2xx)"
                }.fold(
                    onSuccess = { it },
                    onFailure = { "invalid arguments: ${it.message}" },
                )
                val rendered =
                    runCatching { JSONObject(outcome) }.getOrNull()?.let(client::pretty) ?: outcome
                SwingUtilities.invokeLater { resultArea.text = rendered }
            }.start()
        }

        ContentFactory.getInstance()
            .createContent(panel, "", false)
            .let { toolWindow.contentManager.addContent(it) }
    }
}
