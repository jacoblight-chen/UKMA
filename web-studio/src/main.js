// The studio's entry point. It is an external module rather than an inline
// script block because the page's CSP is `script-src 'self'` (MC-UI-06): an
// inline block would need 'unsafe-inline', which the policy forbids. Keeping
// the bootstrap here means a memory whose summary contains markup can never
// become code.
import { start } from './app.js';

start(document);
