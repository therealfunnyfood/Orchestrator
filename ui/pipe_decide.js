"use strict";

// Content pipeline board, decisions (P18 gate menu on stage headers, P16 A/B/C pick cards). Uses the head and cell hooks.
// Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: textContent / properties only, never innerHTML.
