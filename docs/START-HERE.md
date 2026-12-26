# Start here: working on stageflow yourself

For someone new to VS Code and Rust. stageflow is built in Rust with AI-assisted coding.

## Two copies: dev and production

| | Dev (the workshop) | Production (the finished product) |
|---|---|---|
| Folder | `Rust power bi dashboard` | `stageflow-app`, beside it |
| What is in it | the code | the finished program, no code |
| How to start | VS Code, **Ctrl+Shift+B** | the **stageflow** icon on the desktop or in the Start menu (`scripts\add_icons.ps1` puts them there), or double-click **stageflow.exe** |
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
5. When the tests pass, save the state in Git (next part): **Ctrl+Shift+G**, a few words, **Commit**.
6. **Terminal > Run Task... > 4. Publish to production**. Close the production window first.

If a test fails, publishing stops and production keeps its version. If a new version turns out
badly, **5. Undo the last publish** puts the one before it back.

## Giving stageflow to somebody else

1. For a new version, raise `version` in `Cargo.toml` (0.2.0 → 0.3.0).
2. In the terminal: `.\make_installer.ps1`. The setup file appears in the `dist` folder.
3. Give them that one file. They double-click it; they need no Rust and no VS Code.
4. Windows may say "Windows protected your PC", because the file has no paid signature: **More info**, then **Run anyway**.

The same file on your own computer updates your installed stageflow. Your projects stay.

## Looking at your own IFC file

On the projects page click **View a model**, choose the file and click **Show the model**.
No other data is needed and nothing is saved. Click a part to see its properties: its
GlobalId, Name or Tag is what your items file needs to have in a column when you later make
a project with progress data.

## Git: save points for your code

Ctrl+S saves a file. A **commit** saves the state of the whole project with a name, and you
can always come back to it, like a save point in a game.

**Make one** when something works, a few times a day:

1. **Ctrl+Shift+G** opens Source Control. "Changes" lists the files you changed.
2. Click a file to see the old lines (red) beside the new ones (green).
3. Write what you did in the box, for example `Change the title of the projects page`.
4. Click **Commit**.

**Go back:**

| You want | Do |
|---|---|
| one file as it was at the last save point | Source Control, right-click the file, **Discard Changes** |
| everything as it was at the last save point | Source Control, the arrow beside "Changes": **Discard All Changes** |
| to see how a file changed over time | open the file, then **Timeline** at the bottom of the Explorer (Ctrl+Shift+E) |
| to take back a commit you already made | in the terminal: `git revert HEAD --no-edit`. It adds a new save point that undoes the last one, so nothing is lost |

Discarding throws your unsaved-in-Git changes away for good. When unsure, commit first.

**What Git does not keep** (see `.gitignore`): `projects` (your own data), `docs/PLAN.md`
(private notes), `target` and `output` (made again by the program). Git is not a backup
either: the history is in the hidden `.git` folder on this laptop, and nothing is sent to
GitHub or anywhere else.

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
| `LNK1104: cannot open file ... stageflow.exe` | a stageflow started from that folder still runs: Ctrl+C in its terminal |
