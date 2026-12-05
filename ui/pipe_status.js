"use strict";

// Content pipeline board, status (P25 stalled-stage heads-up, P30 archive finished items). Stub from the wave-3 seam commit (S0): Slice 4 builds it.
// Loaded after app.js: adds to the board only by pushing into PIPE_HOOKS (see pipeBoard).
// Every manifest string is agent-written: textContent / properties only, never innerHTML.
// Archives only through the window's IPC op pipeline_archive; never decides a stage.
