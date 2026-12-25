# Start here: working on stageflow yourself

For someone new to VS Code and Rust. stageflow is built in Rust with AI-assisted coding.

## Two copies: dev and production

| | Dev (the workshop) | Production (the finished product) |
|---|---|---|
| Folder | `Rust power bi dashboard` | `stageflow-app`, beside it |
| What is in it | the code | the finished program, no code |
| How to start | VS Code, **Ctrl+Shift+B** | double-click **Start stageflow** |
| Address | http://127.0.0.1:3001 | http://127.0.0.1:3000 |
| May it break? | yes, that is what it is for | no: it only changes when you publish |

Both can run at the same time. Each has its own `projects` folder, so a test in dev
never touches your real projects. "Production" here still means this computer only.

## Once: get VS Code ready

1. Open VS Code, then **File > Open Folder...** and choose `Rust power bi dashboard`.
   Open the whole folder, not a single file.
2. If it asks whether you trust the authors, choose **Yes**: the buttons need it.
3. It offers the recommended extension **rust-analyzer**: click **Install**. It underlines
   mistakes while you type and explains a word when the mouse is over it.

VS Code is the right one. Visual Studio (the purple one) is a different, bigger program for
C# and C++; only its Build Tools are needed, and they are installed.

## Every day

1. **Ctrl+Shift+B** builds your code and opens the page.
2. Change something in `src`, then **Ctrl+S** to save.
3. Click in the terminal at the bottom, **Ctrl+C** to stop, then **Ctrl+Shift+B** again.
   A running program keeps the old code until then.
4. When it looks right: **Terminal > Run Task... > 2. Test**.
5. When the tests pass: **Terminal > Run Task... > 4. Publish to production**.
   Close the production window first.

If a test fails, publishing stops and production keeps its version. If a new version turns out
badly, **5. Undo the last publish** puts the one before it back.

## Your first change

1. Press **Ctrl+P**, type `setup_web.rs`, press Enter.
2. Press **Ctrl+F** and find `Open a project, or make one`.
3. Change the words between the quotes, and leave the quotes and the `<p ...>` parts alone.
4. Save, stop, **Ctrl+Shift+B**. Your words are on the projects page.
5. **Ctrl+Z** in the file takes the change back.

## Where things are

| To change... | open |
|---|---|
| the projects page and the four setup steps | `src/setup_web.rs` |
| what the setup guesses (columns, stage order) | `src/setup.rs` |
| the studio (the main screen) | `src/studio.rs` |
| the charts under the model | `src/visuals.rs` |
| the report pages | `src/web.rs` |
| the KPIs (the DAX measures) | `src/kpi.rs` |
| the 3D viewer | `viewer/src` (then task 3, "Rebuild the 3D viewer") |
| an example's stages, colours or filters | `configs/*.toml`: plain settings, no Rust. The easiest place to begin |

## When something goes wrong

| You see | It means |
|---|---|
| `error[E...]` and a line like `src/setup_web.rs:136:20` | a mistake in the code, at line 136. Ctrl+click it to go there. Start with the first error; the later ones often come from it |
| `Access is denied` while building | the old dev program still runs: Ctrl+C in its terminal |
| `Is stageflow already running?` | the same: stop the other one |
| the page looks unchanged | save, stop and start again, then reload the page (F5) |
| "the production stageflow is running" | close its window, then publish again |
