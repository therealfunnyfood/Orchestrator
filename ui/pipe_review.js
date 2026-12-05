"use strict";

// Content pipeline board, review (P17 batch review, P19 redo chips). Stub from the wave-3 seam commit (S0): Slice 1 builds it.
// Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: textContent / properties only, never innerHTML.
// Decides only through pipeSend / pipePick in app.js (the one send site per op), never ipcCall.
