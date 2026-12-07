# Plan: UI scroll and small bugs

Branch `ui-bugs` (its own worktree), off main `d08628f`. Line numbers are
from that commit. Builder: Sonnet. Planner answers questions via message_session.

**Do not touch** the Share panel (other threads edit it on `share-s4`), `renderSettings`
(its keep-place fix is merged and reviewed), or `scrollState`/`restoreScroll` (app.js:318-345).

Tests follow the existing pattern in `tests/settings_scroll_ui.rs`: `include_str!` of the UI file,
static checks on one function's source, and `node` where a function can run on its own. There is
no `ui/test/` folder and no jsdom; don't add npm dependencies.

Every subtask, before commit: `node --check ui/app.js` (and `node --check ui/pipe_review.js` for S3),
`cargo test -q --test <its test file>`, and the mutation check: undo each fix one at a time and
confirm its test fails; list the mutations tried in the commit message.

Subtasks touch different files/functions; S2 and S3 both edit app.js but in different functions,
so run them one after the other (S1 can run any time).

---

## S1: CSS overflow and cut-off (ui/app.css only)

Test file: `tests/ui_css_overflow.rs`. Helper: `fn rule(sel: &str) -> String` that finds the line
starting with `sel + " {"` in app.css (after `replace("\r\n", "\n")`) and returns up to the `}`.
For new rules, add them as their own one-line rule so the helper finds them.

1. **New-thread dialog taller than the window is cut off, no scrollbar.** app.css:325 `.dlg-bg`
   is `position: fixed; inset: 0` with `padding-top: 10vh` and no overflow; the dialog (6-row task
   textarea, `resize: vertical`) runs off the bottom on a short window and can't be reached.
   Fix: add `overflow-y: auto; overscroll-behavior: contain; padding-bottom: 24px;` to `.dlg-bg`.
   Check: `rule(".dlg-bg")` contains `overflow-y: auto`.

2. **Plan/API mix and plan-usage popover runs off the top.** app.css:502 `.mixpop` is anchored by
   `bottom` above the status bar (app.js:1293-1295, 1363-1364, 3307-3309) with no height limit;
   mix + plan usage is taller than a short window and the top is cut off.
   Fix: add `max-height: calc(100vh - 44px); overflow-y: auto; overscroll-behavior: contain;` to `.mixpop`.
   Check: `rule(".mixpop")` contains `max-height` and `overflow-y: auto`.

3. **Command palette list taller than a short window.** app.css:253 `#qi-list { max-height: 420px }`
   under a box at `top: 8px`: below ~470px window height the list runs off the bottom.
   Fix: `max-height: min(420px, calc(100vh - 80px));`.
   Check: `rule("#qi-list")` contains `calc(100vh`.

4. **First-run setup: top of a tall step is unreachable.** app.css:529 `.setup-bg` is a scroll
   container with `display: grid; place-items: center`: when `.setup` is taller than the window
   it overflows upward, where it can't be scrolled to.
   Fix: in `.setup-bg` change `place-items: center` to `place-items: start center`; in `.setup`
   (app.css:530) add `margin-block: auto;` (auto margins centre it when it fits and drop to 0
   when it doesn't).
   Check: `rule(".setup-bg")` does not contain `place-items: center;`; `rule(".setup")` contains `margin-block: auto`.

5. **Wide markdown tables and long URLs/inline code push pages sideways.** `.md` (app.css:205-221)
   has no wrapping and `.md table` (218) no width limit: a wide table in the chat log makes the
   whole `#scroller` scroll horizontally; long inline code/links overflow brief, doc and Needs cards.
   Fix: add the rule `.md { overflow-wrap: break-word; }` and to `.md table` add
   `display: block; max-width: 100%; width: max-content; overflow-x: auto;`.
   Check: `rule(".md")` contains `overflow-wrap`; `rule(".md table")` contains `overflow-x: auto` and `max-width: 100%`.

6. **Long paths/URLs overflow Queue and Needs cards, the step player and page subtitles.**
   `.qcard` (608), `.ndcard` (668), `.nd-player` (691), `.ndcard .nd-more` (`white-space: pre-wrap`,
   684), `.nd-pdo` (pre-wrap, 693) and `.page .sub` (277: Settings shows the config path, Money/Brief
   show the workspace path) have no wrap rule.
   Fix: add one rule `.qcard, .ndcard, .nd-player, .page .sub { overflow-wrap: anywhere; }`
   (place it right after `.nd-player` at app.css:691).
   Check: the file contains that exact selector list with `overflow-wrap: anywhere`.

7. **Queued-messages box above the composer grows without limit.** `.queue` (app.css:473) has no
   max-height; ten-plus queued messages squeeze the chat log to nothing.
   Fix: add `max-height: 30vh; overflow-y: auto;` to `.queue`.
   Check: `rule(".queue")` contains `max-height`.

Verify: `cargo test -q --test ui_css_overflow`. Optional visual check, headless only (never a
visible window): not required.

Out of scope: `.suggest` popup height, pipeline CSS (`.pipe-*`), the Share panel.

---

## S2: Queue, Needs, sweep and Brief keep or reset their place (ui/app.js)

Test file: `tests/ui_keep_place.rs` (copy the `fn render_settings` slicing pattern: find
`function NAME(` and slice to the next `"\n}\n"`).

1. **Queue page rebuilds on every state push (jank, thumbnails reload).** The chat composer's
   queued-messages panel and the Queue page share one `lastSig` key: `renderQueue()` at
   app.js:2494 calls `changed("queue", [k, q])` and `renderQueuePane()` at app.js:1469 calls
   `changed("queue", [...])`. `loadState` → `renderChrome` → `renderQueue` (app.js:286) then
   `renderQueuePane` (app.js:268), so each overwrites the other's signature and the Queue page is
   always "changed".
   Fix: app.js:2494 change the key to `changed("msgqueue", [k, q])`. Leave the `lastSig.queue = null`
   lines (587, 1954, 2420, 2437) as they are: they belong to the Queue page.
   Test: collect every `changed("<key>"` literal in app.js and the `ui/pipe_*.js` files; assert no key
   appears twice. (Mutation: revert to `"queue"` → fails.)

2. **Needs: entering/leaving the step player or moving to the next step keeps the old scroll.**
   app.js:2160-2161 takes `scrollState(pane)` from whatever was shown and restores it onto the new
   view: list → player lands mid-page, next step opens scrolled down, player → list jumps to the
   player's offset.
   Fix in `renderNeedsPane`, replacing app.js:2160-2161:
   ```js
   const P = ND.player;
   const view = P ? `player:${P.id}:${P.intro ? "intro" : P.finish ? "finish" : P.i}:${P.stuck ? 1 : 0}` : "list";
   const keep = pane.dataset.view === view ? scrollState(pane) : null;
   pane.dataset.view = view;
   if (P) { renderNeedsPlayer(pane); if (ND.player) restoreScroll(pane, keep); return; }
   ```
   (`if (ND.player)`: `renderNeedsPlayer` may drop the player and re-render the list itself,
   app.js:1859; the outer restore must not then apply the player's place to the list.)
   Check the real field name for "stuck" in `ND.player` (app.js:1852: `stuck`) before using it.
   Test: in `renderNeedsPane`, `pane.dataset.view === view` appears before `scrollState(pane)`, and
   `if (ND.player) restoreScroll` is present.

3. **Sweep (one-at-a-time) opens the next item scrolled down.** `renderSweep` (app.js:2003-2135)
   restores `keep` from the previous item; the old anchor id is gone so `restoreScroll` falls back
   to the old `scrollTop`. Also the shared pane's `dataset.view` must be set so leaving the sweep
   resets the list.
   Fix: right after `const keep = scrollState(pane);` (app.js:2004) add `pane.dataset.view = "sweep";`.
   At app.js:2134 change `restoreScroll(pane, keep);` to
   `restoreScroll(pane, keep && keep.anchor === v.id ? keep : null);`
   (`v` is the item shown, the same one whose id is put on `box.dataset.anchor` at app.js:2034).
   Test: `renderSweep` contains `keep.anchor === v.id` and `pane.dataset.view = "sweep"`.

4. **Queue page: same view mix-up with the sweep.** `renderQueuePane` (app.js:1471) uses `keep`
   even when the pane last showed the sweep.
   Fix: replace app.js:1471 with
   `const keep = pane.dataset.view === "list" ? scrollState(pane) : null;` followed by
   `pane.dataset.view = "list";`. (Pass-through to `renderSweep` at 1470 happens before this line,
   which is correct.)
   Also in `renderNeedsPane`, the list `view` is `"list"` (item 2), so leaving the sweep resets.
   Test: `renderQueuePane` contains `pane.dataset.view === "list" ? scrollState(pane) : null`.

5. **Brief (lessons/notes page) jumps to the top after every Save.** `renderBrief` (app.js:1392)
   does `pane.textContent = ""` and rebuilds; Save calls it (app.js:1420).
   Fix:
   - At the start: `const keep = scrollState(pane);` before `pane.textContent = "";` (line 1394).
   - In `section(...)` (app.js:1402-1425): create `const box = h("div"); box.dataset.anchor = field;`,
     `page.append(box)`, and append everything this helper currently appends to `page` (the
     `set-section` header, the `sub`, `view`, `ta`, `row`) to `box` instead. CSS selectors
     `.brief-page .md / textarea / .row` still match (descendants).
   - At the end (after `pane.append(page);`, app.js:1440): `restoreScroll(pane, keep);`.
   Test: `renderBrief` has `scrollState(pane)` before `pane.textContent = ""`, `restoreScroll(pane, keep)`
   after `pane.append(page)`, and `dataset.anchor = field`.

Verify: `node --check ui/app.js`; `cargo test -q --test ui_keep_place`; also re-run
`cargo test -q --test settings_scroll_ui` (shared helpers must be untouched).

Out of scope: Settings, `scrollState`/`restoreScroll` themselves, Queue card markup.

---

## S3: Threads page race, Pipelines/Doc/Review scroll (ui/app.js, ui/pipe_review.js)

Test file: `tests/ui_render_races.rs`.

1. **Threads (Manage) page can show twice, loses scroll and the filter box loses focus.**
   `renderManage` (app.js:3844-3941) empties the pane (3854) before `await efficiencyView()` /
   `await timingView()` (3937-3938) and appends after. Two overlapping calls (a state push from
   `loadState` app.js:267 while the user types in the filter, each keystroke at 3868 also calls it)
   both clear, both append: two `.page` divs side by side; the second reads `scrollTop` from an
   empty pane (0). A state push while typing in the filter rebuilds the input and drops focus.
   Fix, same pattern as `renderSettings`:
   - Add `let manageGen = 0;` above the function; first line inside: `const gen = ++manageGen;`
     (before the `await api("/api/all-threads")`).
   - Delete `const scrollTop = ...` (3853) and `pane.textContent = "";` (3854).
   - Replace the end (`pane.append(page); page.scrollTop = scrollTop;`, 3939-3940) with:
     ```js
     if (gen !== manageGen) return;
     const old = $(".page", pane);
     const top = old && pane.dataset.scope === S.manageScope ? old.scrollTop : 0;
     const act = document.activeElement;
     const typing = act && pane.contains(act) && act.classList.contains("search");
     pane.dataset.scope = S.manageScope;
     pane.replaceChildren(page);
     page.scrollTop = top;
     if (typing) { search.focus({ preventScroll: true }); search.setSelectionRange(search.value.length, search.value.length); }
     ```
   - Simplify 3868 to `search.oninput = () => { S.manageFilter = search.value; renderManage(); };`
     (the refocus now happens inside, and the old global `$(".search")` is gone).
   - The early-return at 3850 (`!changed(...) && $(".page", pane)`) stays.
   Test: in `renderManage`, `const gen = ++manageGen` before the first `await `; `if (gen !== manageGen) return;`
   after the last `await ` and before `pane.replaceChildren(page)`; no `pane.textContent = ""`;
   `pane.contains(act)` before the swap. Mutation: remove the gen check, restore `textContent = ""`.

2. **Pipelines: picking another pipeline opens it scrolled down.** `renderPipelines` keeps
   `scrollTop` (app.js:4431) even when the shown pipeline/workspace changed.
   Fix: app.js:4431 →
   `const scrollTop = pane.dataset.shown === shown ? $(".page", pane)?.scrollTop || 0 : 0;`
   (must stay before `pane.dataset.shown = shown;` at 4433).
   Test: that exact expression appears in `renderPipelines` before `pane.dataset.shown = shown`.

3. **Doc tab: ↻ Reload jumps to the top.** `renderDoc` (app.js:2685-2707) rebuilds from scratch.
   Fix: before `pane.textContent = "";` (2688) add
   `const top = pane.dataset.key === t.key ? $(".page", pane)?.scrollTop || 0 : 0;`; after
   `pane.append(page);` (2706) add `pane.dataset.key = t.key; page.scrollTop = top;`.
   Test: `renderDoc` reads `pane.dataset.key === t.key` before `pane.textContent = ""` and sets
   `page.scrollTop = top` after `pane.append(page)`.

4. **Pipeline review overlay: next/previous item keeps the previous item's scroll.**
   `pipeReviewGo` (ui/pipe_review.js:76-80) re-renders into the same scrolling `.pipe-review` box.
   Fix: after `pipeReviewRender();` in `pipeReviewGo` add `PR.box.scrollTop = 0;`.
   Test: `pipeReviewGo` source (include_str `../ui/pipe_review.js`) contains `scrollTop = 0`.

Verify: `node --check ui/app.js; node --check ui/pipe_review.js`; `cargo test -q --test ui_render_races`.

Out of scope: other pipe_*.js files, `.pipe-wrap` horizontal scroll, Money (renders only on tab open).

---

## Checked and fine (no change)

Settings keep-place (merged 9a784c5); Queue/Needs list keep-place (0.6.5); `#panes`/`.pane`/`.page`
flex chain (scroll containers get min-size 0); chat `#scroller`; side tree; status bar does not cover
content (`#shell` is `100vh - 22px`); lightbox, pipe sheet lightbox, chat search results; Preview
(keeps its page, only rebuilds parts).
