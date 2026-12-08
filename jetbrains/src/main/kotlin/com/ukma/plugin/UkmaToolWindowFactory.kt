package com.ukma.plugin

import com.intellij.openapi.project.Project
import com.intellij.ui.components.JBLabel
import com.intellij.ui.components.JBTextArea
import com.intellij.ui.content.ContentFactory
import com.ukma.plugin.client.UkmaClient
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
 * Shows server reachability, the registered `ukma_*` tools grouped by domain,
 * and — for the selected tool — an argument editor (JSON) and a result pane.
 * Selecting a tool and pressing **Run** calls it against the UKMA server
 * (`/call`) and renders the pretty-printed result (or the error) in the pane.
 *
 * The plugin is a *client*: it carries no analysis / indexing / model logic;
 * this window only lists tools, invokes them, and renders the response.
 */
class UkmaToolWindowFactory : com.intellij.ui.toolWindow.ToolWindowFactory {
    override fun createToolWindowContent(
        project: Project,
        toolWindow: com.intellij.ui.toolWindow.ToolWindow,
    ) {
        val client = UkmaClient()
        val status = JBLabel("UKMA: connecting…")
        val toolCombo = JComboBox<Array<String>>()
        val runButton = JButton("Run")
        val argsArea = JBTextArea(5, 40).apply { text = "{}" }
        val resultArea = JBTextArea(12, 40).apply { isEditable = false }

        // `toolCombo` item -> the tool name it represents.
        val toolByName = linkedMapOf<String, String>()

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
            val labels = mutableListOf<String>()
            for ((domain, tools) in domains.toSortedMap()) {
                for (tool in tools) {
                    val label = "$domain › $tool"
                    labels.add(label)
                    toolByName[label] = tool
                }
            }
            SwingUtilities.invokeLater {
                status.text =
                    if (reachable) "UKMA server reachable — ${domains.values.sumOf { it.size }} tools"
                    else "UKMA server unreachable"
                toolCombo.items = labels.toTypedArray()
            }
        }.start()

        // Run the selected tool and render the result in the pane.
        runButton.addActionListener {
            val label = toolCombo.selectedItem as? String ?: return@addActionListener
            val tool = toolByName[label] ?: return@addActionListener
            val argText = argsArea.text.ifBlank { "{}" }
            resultArea.text = "calling $tool …"
            Thread {
                val outcome = runCatching {
                    val args = JSONObject(argText)
                    client.call(tool, args)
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
