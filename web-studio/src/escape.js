// HTML escaping. Every dynamic value that reaches the DOM goes through here.
//
// The studio builds markup with template strings, so escaping is not optional:
// a memory summary is user-controlled text and must never be able to introduce
// an element. There is exactly one escape function, and the renderers in
// `render.js` are the only place allowed to build markup (MC-UI-06).

const ENTITIES = {
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
  "'": '&#39;',
};

/**
 * Escape text for interpolation into HTML text or a quoted attribute.
 *
 * Both quote characters are escaped, so the same function is safe inside
 * `attr="..."` and `attr='...'`.
 *
 * @param {unknown} value
 * @returns {string}
 */
export function escapeHtml(value) {
  if (value === null || value === undefined) return '';
  return String(value).replace(/[&<>"']/g, (ch) => ENTITIES[ch]);
}

/**
 * Build a `data-*` attribute value from an id.
 *
 * Ids come from the server but are still treated as untrusted: they are escaped
 * and stripped of characters that could break out of an attribute even after
 * escaping (defence in depth, not a substitute for `escapeHtml`).
 *
 * @param {unknown} value
 * @returns {string}
 */
export function attributeValue(value) {
  return escapeHtml(value).replace(/[\u0000-\u001f]/g, '');
}

/**
 * Escape a value for the `ukma://` link form, allowing only the characters a
 * namespace segment may contain.
 *
 * @param {unknown} value
 * @returns {string}
 */
export function namespaceSegment(value) {
  return String(value === null || value === undefined ? '' : value)
    .replace(/[^A-Za-z0-9._:-]/g, '-');
}
