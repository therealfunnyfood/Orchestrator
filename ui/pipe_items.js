"use strict";

// Content pipeline board, items (P24 progress + ETA, P7 timeline card). Uses the item hook and extras.eta.
// Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: textContent / properties only, never innerHTML.
