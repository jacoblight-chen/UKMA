/**
 * HTML escaping for the review webview (MC-UI-06).
 *
 * A webview is the one place this extension renders markup, and it renders text
 * a memory author controls. Every interpolated value goes through `escapeHtml`,
 * and the webview's content security policy forbids inline script, so an escaped
 * failure still cannot execute.
 */

const ENTITIES: Record<string, string> = {
    "&": "&amp;",
    "<": "&lt;",
    ">": "&gt;",
    '"': "&quot;",
    "'": "&#39;",
};

/** Escape text for interpolation into HTML text or a quoted attribute. */
export function escapeHtml(value: unknown): string {
    if (value === null || value === undefined) {
        return "";
    }
    return String(value).replace(/[&<>"']/g, (character) => ENTITIES[character]);
}

/** Escape a value for an attribute, dropping control characters as well. */
export function attributeValue(value: unknown): string {
    return escapeHtml(value).replace(/[\u0000-\u001f]/g, "");
}
