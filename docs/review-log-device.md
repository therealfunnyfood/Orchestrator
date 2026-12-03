# Review log: device preview

- 2026-12-03 | review-device-s1 | 68852bf | PASS-WITH-NITS | no IPC/token/origin bypass; MED dead Checked.host (web.rs:58); LOW line-end anchor in sandbox test (mod.rs:329); LOW no frame-ancestors (S6/D6); 5 mutations caught; frame UI test not run
- 2026-12-03 | rereview-device-s1 | 9b78088 686f452 | PASS-WITH-NITS | both fixed (host dropped; whole-line match); 3 same-line mutations caught (block-comment, // in string, ; removeAttribute); LOW pre-existing: /* on prior line or separate removeAttribute line evades static test (mod.rs:326), needs runtime frame test; 795 tests pass
