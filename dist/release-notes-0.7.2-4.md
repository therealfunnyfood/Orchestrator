## 0.7.2-4

Cheaper orchestrator turns, and less repeated text in chat.

- **New:** the orchestrator keeps a small task list in a hidden `.orchestrator/` folder in your project (open tasks show up in its context). Only the orchestrator can add or update tasks, and files with size limits or links are refused.
- **Changed:** the orchestrator's handoff prompt is shorter. Worker threads still get the full one.
- **Fixed:** the orchestrator's final reply is hidden when it only repeats a message it just sent you in the same turn. Anything with new words, a "not", or different numbers is always shown.
