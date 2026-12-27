# stageflow

A general tool, written entirely in Rust, for any data where **items move through ordered stages over time**: façade units from production to installation, manufacturing batches from release to dispatch, tickets, orders. A small config file names the stages and columns, and stageflow finds where every item is now. Later milestones add KPIs, cycle times, stuck items and a web dashboard.

It started as a Rust rebuild of a Power BI unit-progress report, made general so the same logic works for other processes.

**Live demo:** https://om-stageflow.vercel.app (read-only, made-up data; the first page can take a few seconds to wake up).

**Built with AI-assisted coding.** Om Bhartiya sets the idea, the features and the look, and tries out the result. The AI assistant (Claude Code) writes the Rust code and its tests.

**Data:** synthetic only. No company data, files or APIs are used.

## Run it

**New here?** [docs/START-HERE.md](docs/START-HERE.md) explains step by step how to work on it in VS Code and how to publish a finished copy that starts with a double-click.

Needs Rust (`rustup`, `cargo`) and, on Windows, the Visual Studio C++ Build Tools. In this folder:

```
cargo test --workspace                             # run the checks (124 + 42 for the 3D viewer)

cargo run -- generate --dataset office             # one building: 308 façade panels, floors, brackets -> output/office
cargo run -- serve --config configs/office.toml    # start here: dashboard at http://127.0.0.1:3000

cargo run -- generate --dataset facade             # three blocks, 300 façade units + model.ifc -> output/facade
cargo run -- generate --dataset batches            # 200 synthetic batches       -> output/batches
cargo run -- build --config configs/facade.toml    # current stage, KPIs, tables
cargo run -- build --config configs/batches.toml   # same command, other dataset

cargo run -- values --config configs/facade.toml   # filter columns and their values
cargo run -- build --config configs/facade.toml --filter block=A --filter level=3,4
cargo run -- serve --config configs/facade.toml    # dashboard at http://127.0.0.1:3000
cargo run -- timeline --config configs/facade.toml --item 107   # one item's path
cargo run -- build --config configs/facade.toml --incremental   # read only new events
cargo run -- model --config configs/facade.toml    # the IFC building model and its links
cargo run -- --help                                # every command and option
```

The interactive 3D viewer is built separately, once (see [3D viewer](#interactive-3d-viewer-webassembly)):

```
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
powershell -File build-viewer.ps1                  # -> viewer/pkg, picked up by serve
```

`serve --open` opens the browser too. `publish.ps1` tests, builds the optimised version and copies it with the examples to `../stageflow-app` (`-Undo` puts the version before it back; the projects there are never touched). `scripts/add_icons.ps1` adds a desktop and Start menu icon for that copy (`-Remove` takes them away).

Options: `generate --count N --seed S --out DIR --until DATE`, `build --out DIR --filter COLUMN=VALUE --incremental --full-refresh`. The same seed always gives the same files, so numbers can be checked by hand.

## The studio (`/studio`)

One screen where the data and the model meet: a **data pane** on the left (each source with its kind, rows and age; the links between the tables; what needs checking), the **3D model** in the middle, the **KPIs** along the top, the **charts** on the right and a **timeline** along the bottom. On a laptop screen it all fits without scrolling. Opening a project goes to the studio; its name is a menu of the other projects; "Report pages" leads to the tabbed dashboard.

Everything acts on everything else, in place, so the camera and the selection stay:

- **Slicers** apply as soon as a value is ticked; long lists have a box to find a value in. The rest of the model becomes ghosts.
- **Click a bar** in "Progress by ..." to filter by it, and again to stop.
- **Click a stage tile** in the strip above the model to leave only its elements solid, in the stage's colour; the rest becomes a faint grey ghost and the item table shows the same items. Ctrl+click adds stages; a second click shows all again.
- **Now / Reached** changes what the tiles count: the items at the stage today, or all that got at least that far. With Reached, clicking "On site" paints everything on site *or further* in the on-site colour.
- **Drag the timeline**, step a day, or press Play: the model, the KPIs (open issues and items that don't move too) and the charts show that day.
- **Click an element** for its properties; thin parts such as steel beams are easy to hit.
- **Data**, **Progress** and **Charts** put those panes away to give the model the room.

**Every stage has a colour of its own**, the same in the tiles, the charts, the lists and the 3D model: what has not started is grey, done is green, and the ones between get strong colours in an order checked so that neighbouring stages stay apart for colour-blind readers too. No set of ten colours stays apart in every pair, so a name and a number always stand beside the colour. Choose others in step 3 of the setup, or in the config under `[stages.colors]`.

**Pages.** Projects about the same building can be tabs of one another: the façade has *Panels* and *Brackets* (see [Brackets](#brackets-a-second-model-inside-the-building)).

**The chart shelf** under the model has three places (a project without a model gets four big ones instead). Click a chart's title to show another one there; the choice is remembered. Each is drawn for the exact size of its card, so the text stays readable:

| Chart | What it answers |
|---|---|
| Progress over time | how many items are started and done, and where the pace of the last four weeks leads (a dashed line and a date; left out when fewer than five items were done lately) |
| ... per week | how many are finished each week |
| Days in each stage | the usual time (the median), the middle half and 9 in 10 of the items, so a few long waits don't hide in an average |
| Stages by ... | where the items of each zone, level or product are now; click a cell to see just those |
| Open issues over time | whether the backlog grows |
| All items | the items as a table; click a row to select its element, click a stage to list only its items |

The left pane ends with **Not moving**: the items that have waited longest, each a click away in the model.

All of these ask for one thing, a frame: the same analysis as the dashboard, for a filter and the events up to a day (`/studio/frame?asof=YYYY-MM-DD&zone=...`, JSON). The model is read once and kept while its file is unchanged. Without JavaScript the slicers still work, as a form.

## More tables (the data model)

Beside the items and their stage history, a project can hold any number of other tables about the same work: a quality-check log, the daily output, deliveries, costs. List the files; nothing else is needed:

```toml
[[tables]]
name = "QC checks"
file = "output/facade/qc_checks.csv"      # CSV or Excel; or sqlite = "...", query = "SELECT ..."

[[tables]]
name = "Daily output"
file = "output/facade/daily_output.csv"
```

stageflow finds how each table meets the items by its values, like a relationship in Power BI's model view: the pair of columns where most of the table's rows find an item value (the QC log's `panel` matches the units' `name`; the daily output's `block` matches `block`). A column of plain numbers only links when its name matches too, so quantities never pass for IDs. It also finds the date column and the number columns (row numbers and `..._id` columns are not added up). `key`, `items_column`, `date` and `date_format` set any of these by hand.

What you get:
- the studio's data pane lists each table, its link ("QC checks → Items by panel = name · 238 of 238 rows · per item") and a small diagram of the model;
- a card per table on the right, with its rows and sums for the items in the filter, and its numbers per week; the timeline replays them with the rest;
- a table that has one key value per item (per item, not per block) adds its row count and sums to each item, so the 3D viewer shows "QC checks · minutes" in the panel's properties and can **colour the model by it**. Numbers with many values are coloured in five ranges, light to dark.

**Linking the model by any property.** The model link no longer needs GlobalIds in your data: `link_property = "Name"` (or `"Tag"`, or any property set value such as `"Pset_Mark.Mark"`) matches the items column `guid_column` against that property of each element, as text with case and spaces ignored. The setup page offers every pair that works, with how many items find an element.

## Connectors: databases and web APIs, with refresh

Data that lives in a database server or behind a web API is named once under `[connections]` and used by `[source]` and by `[[tables]]`, the way Power BI's Get data → SQL Server / PostgreSQL / Web works:

```toml
[connections.plant_api]
kind = "api"                              # api, postgres, sqlserver or sqlite
url = "http://127.0.0.1:3002/api"
records = "data"                          # where the rows are in the answer (a key or a /json/pointer)
next = "next"                             # the next page's address (default: "next", else the Link header)
headers = { Authorization = "Bearer ${PLANT_API_TOKEN}" }
refresh_minutes = 15

[connections.erp]
kind = "postgres"
connect = "host=db.local user=report password=${ERP_PASSWORD} dbname=plant"
# kind = "sqlserver"
# connect = "server=tcp:sql1,1433;user id=report;password=${ERP_PASSWORD};database=Plant;TrustServerCertificate=true"

[source]
connection = "plant_api"
items  = "/panels?size=500"               # for an API, the path after its url
events = "/steps?size=500"                # for a database, a table name or a SELECT

[[tables]]
name = "QC checks"
connection = "erp"
query = "SELECT panel, checked_on, minutes FROM qc"
```

- **Secrets stay out of the file.** `${NAME}` is read from an environment variable when the connection opens; a password written straight into `connect` is refused. Pages show where a connection points (host, database, API path) but never its secrets, and an API address is shown without its query string.
- **API answers** become columns: nested objects as `location.block`, lists as JSON text, null as empty. Pages are followed up to 1000.
- **Databases** are read with each value as text, as a CSV export would hold it (a SQL Server date at midnight becomes a date). A single word is a table name (`dbo.units` → `SELECT * FROM [dbo].[units]`).
- **Refresh.** Each query's rows are kept as a CSV copy (`output/cache/<config>/`, or `projects/<name>/cache/`). Pages read the copy while it is younger than `refresh_minutes`; the server fetches older ones in the background every minute, and the studio's **Refresh now** fetches at once. The data pane shows each copy's age and rows; when a fetch fails, the last copy stays in use and the pane says why. An open studio shows **New data arrived · Reload** when a refresh brought new rows.

To try it with nothing real behind it, `stageflow demo-api --live` serves the synthetic façade data as paged JSON on 127.0.0.1:3002 (units nested under `location`; with `--live` the stage history grows by a day each minute; `--token X` asks for a bearer token). Then open `configs/facade_api.toml`.

**PostgreSQL, tried on a real server.** `configs/facade_pg.toml` reads the same synthetic data from a local PostgreSQL 18 database (`scripts/load_postgres.sql` makes its tables with real types: integers, dates, booleans). Its build gives exactly the same results as the CSV files, booleans arrive as true/false like a CSV's, and a row added in the database shows up after "Refresh now". A wrong password gives PostgreSQL's own message ("password authentication failed for user ..."). 

**SQL Server, tried on a real server.** `configs/facade_mssql.toml` reads the same data from SQL Server 2025 Express on this computer, signing in with the Windows account. `scripts/sqlserver_local_only.ps1` (as administrator, once) makes a fresh Express answer on 127.0.0.1:1433 and nowhere else; `scripts/load_sqlserver.ps1` makes the tables with real types (integers, decimals, dates, bits, fixed-width text). All seven result tables equal the CSV files' byte for byte. Each query runs in a transaction that is undone, so reading can't change anything. Signing in with a SQL user name and password has only been tried with a wrong one.

### What happens when a source misbehaves

- **It is down.** Pages keep showing the last copy at once and say how old it is; the reason is shown once, in words ("nothing answers at http://...: is it running?"). It is left alone for 30 seconds before the next try, so a page that reads four tables doesn't wait four times.
- **It is slow.** While the server runs, an old copy is shown and the fetch goes on behind the page. Connecting may take 10 seconds, a query 2 minutes. An API that answers "busy" (429, 502, 503, 504) is asked twice more.
- **Its address changes.** A copy belongs to the address and the query, so another database never shows the first one's rows.
- **Its key.** Passwords can hold any character. A key goes only to the site in the config: a "next page" on another site is refused, and redirects are not followed with a key. PostgreSQL connections are opened read-only.
- **Its pages.** Besides `next`, an API that only numbers its pages can be read with `page_param = "page"`.
- **On the command line**, `build` says how old each copy is, and `build --refresh` fetches everything first.

## Three test scenes (all synthetic)

To see the tool on data that is not the façade, `stageflow generate --dataset modular|steel|factory` makes three made-up projects, each kept in different places on purpose:

| Scene | What it is | Where each table lives | 3D model, linked by |
|---|---|---|---|
| `modular` | 66 housing modules made in a factory and craned onto three terraces | modules in **Excel** (date cells); stage history in **PostgreSQL** (`scripts/load_modular.sql`); QA inspections from the **API**; snags in CSV with day-first dates | IFC, each module's **Tag** (the data has no GUIDs) |
| `steel` | 121 columns, beams and rafters of a hall, erected zone by zone | members and erection log in **SQLite**; truck deliveries per zone in CSV (many members share one zone) | glTF, each node's **name** (the member mark) |
| `factory` | 120 bathroom pods through Cut → Weld → Paint → Assemble → Test → Ship on four lines | everything from one **live API** (`demo-api --dir output/factory --port 3004 --live pod_steps.done_at` adds a day each minute) | glTF, each pod's IFC **GlobalId**; six workstations belong to no row |

Their configs are `configs/modular.toml`, `configs/steel.toml` and `configs/factory.toml`. `demo-api` serves any folder: every CSV in it is a table at `/api/<name>`. The same files also go through the setup page (paths instead of uploads) and give the same numbers as the hand-written configs (the factory as of its last file date, without the live growth).

### The 3D view: the model on the whole screen

"3D model" (in the studio's top row and as a tab of the report pages) or "Full screen" on any model picture gives the model the whole window: stages and filters in a panel at the left, the selected element at the right, and at the bottom the timeline and all the tools with icons (views, display, colour, levels). "Side panel" puts the left panel away, "Full screen" hides the browser too, Esc or "Close" goes back. An address that ends in `#3d` opens it straight away, for example `http://127.0.0.1:3000/studio#3d`.

**Section** cuts the model open: two sliders for each direction (West to East, South to North, height) keep the part between them. Cut parts get a solid face (in IFC models; glTF parts stay open), floors show as grey bands, and what is cut away can't be clicked. **Measure** gives the distance between two clicked points, and how much of it goes west to east, south to north and up. The mouse catches corners (square) and edges (diamond) of the part under it. Both work together and in every display. Esc drops the point, then ends measuring.

### The watched folder

```toml
[model]
folder      = "C:/models/tower"   # the latest IFC or glTF file saved here is used
guid_column = "model_guid"
file        = "start.ifc"         # optional: what to show until the first one arrives
```

Save or export a model into the folder from any design tool. While `serve` runs, stageflow looks there every two seconds, copies the new file, checks it and shows it, with what is new, changed or gone since the last one ("Show in 3D" colours those parts). A page nobody touches updates itself; one in use shows a button. A file that is half saved, broken, in a tool's own format (.rvt, .dwg) or that matches no item is not used: the last good model stays and the Data pane says why. Nothing in the folder is changed. To go back, copy the older file in again. The project's own CSV and Excel files are noticed the same way when they are saved again. On the setup page it is "or a folder to watch".

To try it: open `configs/office_folder.toml` and copy `output/office/model-v2.ifc` into `output/office/incoming`.

### The office: one building

`stageflow generate --dataset office` makes the first example to open: an invented office with eight levels that steps back twice, 308 façade panels put up level by level (about one a day), its floors, roofs and lift core as a context model, and two brackets per panel. `configs/office.toml` shows the panels and `configs/office_brackets.toml` the brackets, as two tabs of one studio. The three-block façade stays as the test data for the database and API examples.

### Brackets: a second model inside the building

A façade panel hangs on brackets: small steel parts fixed to the edge of the floor slab. `stageflow generate --dataset brackets` (after the façade) makes two for each panel, 600 in all, each from five parts (a plate, two fins, a web and an arm; drawn half as big again as real ones, to be seen on a whole building). They have their own steps, Ordered → Checked → Stored → On site → Fitted, and those of a panel are up before it comes to site.

Such small parts mean little on their own, so the config draws the building around them:

```toml
[model]
file          = "output/brackets/brackets.ifc"
guid_column   = "bracket"
link_property = "Tag"
context       = "output/facade/model.ifc"   # a ghost around the model: an outline per element, never clicked or counted

[[pages]]                                   # tabs in the studio
name   = "Panels"
config = "facade.toml"                      # a file beside this one
```

It is a concept on synthetic shapes: with a detailed model from a design tool, its own bracket elements would take their place.

A config can mix places: `[files]` for some tables and `[from]` for others, e.g. `events = { connection = "factory_db", query = "SELECT ..." }`.

## Get data: your own data, set up in the browser

```powershell
cargo run -- serve                                 # no --config: opens on the projects page, http://127.0.0.1:3000
```

The projects page lists the examples and your own projects, with **New project**. Four steps, like Get Data and Power Query in Power BI, with nothing to write by hand:

| Step | What you do | What stageflow guesses |
|---|---|---|
| 1. Data | items, stage history, issues (optional), other tables (optional): each a file (uploaded, or a path on this computer) or a table from a **database or API** you connect here; and a 3D model (optional, IFC or glTF) | a database's tables, offered as you type |
| 2. Columns | check the guesses against the first rows of each file | the ID column (different in every row), the matching ID column in the other files (even when it is named differently), the stage and date columns, how the dates are written (e.g. 18.12.2026), the slicers (columns with a few repeated values) and the issue columns |
| 3. Stages | put the stages in order, mark the one that means done | the order: by each item's own path (which stage more items reached first) |
| 4. Model and finish | pick the column that links items to the model's elements | the column whose values match the most elements, e.g. "300 of 300 items match an element" |

Finish writes `projects/<name>/project.toml`, a normal config file (it can be edited by hand), checks that the dashboard can be made from it, and opens it. CSV and Excel files are read (`.xlsx`, `.xlsm`, `.xls`, `.ods`, with the column names in the first row; Excel date cells become dates). An uploaded file is copied into `projects/<name>/data`; a path is read where it is. `projects/` holds your own data: keep it out of anything you publish.

**Files as other programs write them.** A CSV may be separated by commas, semicolons, tabs or bars, be UTF-8, UTF-16 or Windows-1250 (Polish letters from an older Excel), use decimal commas, and have short or empty rows. When one workbook holds several tables, give it in each box and pick the sheets in step 2; a config names a sheet as `book.xlsx#History`. Dates may carry a time or a time zone (`2026-12-18T14:30:00Z`): the day is used.

**Databases and APIs.** "Connect a database or API" takes PostgreSQL, SQL Server, a SQLite file or a web API, tries it at once and says what is wrong if it fails. The password or key is kept in the program's memory only: the project's files hold the name of an environment variable, and after a restart the studio asks for it again unless that variable is set.

The server answers only pages opened as 127.0.0.1 or localhost, and form posts only from its own pages, so a web page elsewhere cannot use it to read files on this computer. `samples/orders` is a small synthetic set shaped unlike the façade data (Excel items, day-first dates, differently named columns) to try the steps with.

## The config file

```toml
name = "Manufacturing batches (synthetic)"

[files]
items  = "output/batches/batches.csv"       # one row per item
events = "output/batches/batch_steps.csv"   # one row per stage reached, with a date
issues = "output/batches/batch_defects.csv" # optional

[columns]
item_id = "batch_no"
stage   = "step"
date    = "step_date"
filters = ["line", "product", "shift"]

[stages]
order = ["Released", "Mixing", "Production", "Quality check", "Packed", "Dispatched"]
done  = "Dispatched"
not_started = "Not released"

[stages.colors]                             # optional: other colours than the usual ones
"Packed" = "#00a0a0"
```

## Data sources (CSV or SQLite)

Everything after loading works on one in-memory table type, so the KPIs, the dashboard and the 3D links do not know where the rows came from. A config names the data in one of two ways:

- `[files]`: CSV files (items, events, optional issues). Any system that can export CSV works with no code.
- `[source]`: a SQLite database. Each of items, events and issues is a SQL query, or just a table name (`units` means `SELECT * FROM units`). The database is opened read-only, so a query can only read.

```toml
[source]
sqlite = "output/facade/facade.db"
items  = "units"
events = "SELECT panel_id, step, date FROM panel_steps ORDER BY date, panel_id"
issues = "issues"
```

`generate` also writes the synthetic data as a database (`output/facade/facade.db`, `output/batches/batches.db`): whole-number columns as INTEGER, the rest as TEXT, dates as `YYYY-MM-DD` text, empty values as NULL. To try it: `stageflow serve --config configs/facade-sqlite.toml`. Checked: `build` from the database and from the CSV files writes byte-identical outputs (every CSV and Parquet file), and block A or B with level 3 or 4 gives the same 28.6-day cycle and 4 issues (1 open).

SQLite is compiled into stageflow (the `rusqlite` crate with `bundled`, MIT licence), so there is nothing to install and no server or sign-in. `build --incremental` still needs an events CSV file; with a database, run a full build. Another database (PostgreSQL, SQL Server) or a web API would be one more reader that returns the same table type.

## What `build` does

1. Reads the items, events and (optional) issues files named in the config.
2. Finds each item's current stage: the furthest stage reached, like the Power Query step "sort by stage order, keep the top row per item".
3. Calculates the KPIs:
   - **Total, Not started, In progress, Done, % completed** (the DAX cards)
   - **Items per stage**
   - **Average days in each stage** before the next one, and the **bottleneck** (the stage with the longest wait)
   - **Average cycle time**, first stage to done
   - **Stuck items**: unfinished items with no move for more than `stuck_after_days`
   - **Issues**: open, solved, average days to solve, by category
4. Writes seven tables to `built/`, each as **CSV and Parquet** (Parquet keeps column types, so Power BI loads it without a "Changed Type" step): `items_current`, `weekly_progress`, `stage_counts`, `stage_moves`, `time_per_stage`, `stuck_items`, `kpi_summary`.
5. Prints the KPI report and a check of rows it could not use (stages not in the config, bad dates, IDs missing from the items file), so nothing is dropped silently.

Extra config sections for the KPIs:

```toml
[issues]
category = "defect"     # issue columns: category, open date, close date (empty = open)
opened   = "opened"
closed   = "closed"

[kpi]
stuck_after_days = 5    # unfinished and no move for more than 5 days = stuck
as_of = "2026-12-18"    # report date; leave out to use the latest event date
```

Checked: an independent Python count from the raw CSVs gives the same totals, done, stuck, bottleneck and open issues for both datasets.

## Filters (the slicers)

`--filter` keeps only the items you choose, then every KPI is recalculated for them, the way a slicer changes the filter context in Power BI:

| You write | Means |
|---|---|
| `--filter block=A` | block A only |
| `--filter level=3,4` | level 3 **or** 4 |
| `--filter block=A --filter level=3,4` | block A **and** level 3 or 4 |

- Only the columns under `[columns] filters` in the config can be used. `values` lists them with their values, like the contents of each slicer.
- A misspelt column or a value that doesn't exist stops with a message listing what is allowed.
- The current stage, the data checks and the report date always come from **all** the data, so a filter never hides a data problem or changes "today".
- Filtered runs write to `built/filtered/`, and `kpi_summary` has a `filter` row saying which filter made it.
- In PowerShell, `level=3,4` works as written (stageflow joins the parts PowerShell splits at the comma).

Checked: an independent Python count gives the same totals, done, stuck and open issues for `block=A, level=3,4` (façade) and `line=Line 2, shift=Night` (batches).

## The web dashboard

`serve` opens the report page in your browser at http://127.0.0.1:3000 (Ctrl+C stops it; `--port N` picks another port). It is laid out like a Power BI report: one header row with the title and the KPIs (total, not started, in progress, done, % completed, stuck, open issues, average cycle), one row of slicers, and three page tabs. Each tab answers one question:

| Tab | Left | Right |
|---|---|---|
| **Overview** | Items by current stage (a tile per stage, in its colour, with count and share), Progress by `<column>` (100% stacked, a part per stage; the column is `[dashboard] breakdown`: `level` for façade, `product` for batches), the item details table (first 200 rows, scrolls inside its card) | the 3D model |
| **Progress & timing** | Days in each stage (each in its colour; the longest has a bold number), Progress over time | Stuck items, Done per week, then the data checks line |
| **Issues** | Issues by category (solved and open), the issue list (open first, then newest) | the 3D model coloured by `has_open_issue`: the few panels with an open issue in orange, the rest blue |

- **Fits the window:** on a screen at least 1100 × 640 px the Overview and Issues tabs fill the window without scrolling the page; only the tables scroll inside their cards. On a narrow screen the two columns stack.
- **Slicers:** one per filter column, each a dropdown of checkboxes. Tick several for OR; columns combine with AND; Reset (first in the row, like a report's Clear button) clears them and stays on the tab. The choices and the tab go in the address (`/?page=issues&block=A&level=3`), so a view can be bookmarked, and switching tabs keeps the filters.

How it is made:
- The page is plain HTML with SVG charts, all written by Rust (`web.rs`, `chart.rs`). No JavaScript and nothing downloaded from the internet. Hover tooltips are SVG `<title>` elements.
- Each page view reads the CSV files again and runs the same `analysis::run` as `build`, so the web numbers and the CLI numbers always agree. Checked: block A or B and level 3 or 4 gives 49 units, a 28.6-day cycle and 4 issues (1 open) in both.
- It listens on 127.0.0.1 only, so other computers cannot open it.
- Colours: the stage-progress ramp and the solved/open pair were checked for colour-blind safety and contrast with a palette validator, light and dark mode separately. Dark mode follows the Windows setting; both modes were checked on screen.

## Timeline (progress over time)

- **Progress over time:** for each week (Monday to Sunday), how many items had started and how many were done by the end of that week. The shaded gap between the two lines is work in progress. A dashed line marks all items, so you can see how far is left. Hover a week to see its numbers.
- **Done per week:** how many items reached the done stage in each week (throughput).
- **Item page:** click any item ID in the dashboard tables, or open `/item?id=107`. It shows the item's details, a Gantt bar for each stage it has been through (each stage's days next to the average for all items; each in its colour) and its issues. `timeline --item` prints the same in the terminal.
- `build` also writes `weekly_progress` (week_end, started_to_date, done_to_date, in_progress, done_in_week) as CSV and Parquet. It follows `--filter` like every other table.

Power BI equivalent: a date table plus running-total measures, for example `CALCULATE([Done], FILTER(ALL(Dates), Dates[Date] <= MAX(Dates[Date])))`, and a drill-through page for one item.

Checked: an independent Python recount of every week matches `weekly_progress` exactly for façade (36 weeks), façade block A (33 weeks) and batches (6 weeks). The last façade week shows 252 started, 219 done and 33 in progress, the same as the KPI cards.

## Incremental load (only new events)

`build --incremental` does not read the whole history again on every run. It keeps the events it has already loaded in a **store** (`output/<dataset>/store/`) and remembers the latest event date in it, the **watermark**. On the next run:

1. The **refresh window** starts `lookback_days` before the watermark (3 days by default).
2. Stored rows dated before the window are kept as they are.
3. Stored rows inside the window are thrown away, and the events file's rows inside the window are loaded instead. So a row that arrived late, or was corrected, within those days is picked up. Running twice on the same file changes nothing.
4. The new watermark is the latest date now in the store.

Files in the store: `events.csv` (all loaded events), `state.toml` (source file, watermark, row count, time of the last load) and `load_log.csv` (one row per load; rows are only ever added: the refresh history).

```toml
[incremental]
lookback_days = 3              # reload the last 3 days before the watermark on every run
# store = "output/facade/store" # default: a store folder next to the events file
```

Safety checks, each stopping with a message instead of giving wrong numbers:
- **History changed:** if the events file has more or fewer rows dated before the window than the store, rows were added or removed outside the window, which an incremental load would miss. It asks for `--full-refresh` or a longer `lookback_days`.
- **Columns changed** or **a different events file** than the store was loaded from: `--full-refresh`.
- Rows whose date can't be read are always reloaded, so the data checks count them once, as in a full build.

Items and issues are still read in full: they are small, and an issue row changes when it is solved, so "only rows after the watermark" would miss that. Events are only ever added, which is what makes them safe to load this way. `serve` and `timeline` read the events file directly, like DirectQuery.

Try it step by step (`--until` writes the data as it looked on an earlier day, with no later events and later-solved issues still open):

```
cargo run -- generate --dataset facade --until 2026-12-04
cargo run -- build --config configs/facade.toml --incremental     # first load: all 2,007 rows
cargo run -- generate --dataset facade --until 2026-12-11
cargo run -- build --config configs/facade.toml --incremental     # takes 93 rows, +63 new
cargo run -- generate --dataset facade
cargo run -- build --config configs/facade.toml --incremental     # takes 97 rows, +61 new
```

The KPI report date stays at the config's `as_of`, so the earlier steps show more stuck items than the full data does.

Power BI equivalent: incremental refresh ("store rows for N years, refresh rows in the last N days"); in Fabric or Data Factory, the watermark pattern.

Checked: after loading the façade data in three steps (4, 11 and 18 Dec), and the batches data in two, all seven output tables are byte-for-byte the same as a full build. A late row dated before the window stops the load with the history-changed message, and `--full-refresh` then loads it.

## 3D model (IFC)

`generate --dataset facade` also writes `output/facade/model.ifc`, a synthetic building model in **IFC4**, the open file format for building models. It has three blocks, a storey for each level and one façade panel (`IfcPlate`) per unit. Each panel is built like a real curtain-wall unit, from parts: an aluminium frame round the edge, glass set back inside it and solid infill where it is not see-through. The panel type picks the layout: a unitised panel has two lites split by a transom, a spandrel panel is solid, a door unit has a door with a fanlight above, and a corner unit has fins standing out from the face. The parts carry IFC surface styles (frame, glass with transparency, infill), so other IFC viewers can show them too. Each panel's `GlobalId` is its unit's `model_guid`, so a panel and its row in `panels.csv` are linked by GUID, the way a model visual is matched to a table in Power BI.

The dashboard's **3D model** card (and `model`, in the terminal) reads the file back:

1. **A small STEP parser** (`ifc.rs`) reads every numbered line (`#126=IFCPLATE(...)`) into objects that point at each other.
2. **Placements:** each panel's position is relative to its storey, the storey's to its building, and so on up to the site. Following that chain gives real 3D coordinates.
3. **Spatial tree:** `IfcRelAggregates` and `IfcRelContainedInSpatialStructure` give each panel its building and storey.
4. **Shape:** each part is an extruded rectangle (`IfcExtrudedAreaSolid` of an `IfcRectangleProfileDef`), which becomes a box of 8 corners; a panel is the list of its parts. A part whose surface style is see-through (`IfcStyledItem` → `IfcSurfaceStyle` → transparency) is marked as glass. Other kinds of shape are counted as "can't draw" rather than guessed. The SVG views draw each panel as one outline box; the 3D viewer draws every part, with the glass a lighter shade of the panel's stage colour, so the stage still reads from a distance.
5. **Drawing** (`view3d.rs`): the corners are turned to one of four views (south-west, south-east, north-east, north-west), tilted 30°, and drawn as SVG. Faces turned away from the eye are left out, and far faces are drawn before near ones (the painter's algorithm). No WebGL and no JavaScript.

In the card:
- Panels are coloured not started / in progress / done, with the same colours as the 100% chart. Hover a panel for its name, unit and stage; click it to open its item page.
- **Slicers:** units outside the filter stay in place but pale, like cross-filtering in Power BI. Block A with levels 3 and 4 shows those two bands lit up on block A and nothing else.
- The item page has an **In the model** card with that unit's panel selected (dark).
- The links above the picture change the view and keep the filter.

Config:

```toml
[model]
file        = "output/facade/model.ifc"
guid_column = "model_guid"     # the items column that holds each element's GlobalId
```

Limits: the reader understands the shapes stageflow writes (extruded rectangles), which is what panels, walls and slabs usually are, but not general meshes or curved shapes. The model is synthetic and its layout is invented: the units of each level share the block's perimeter, so a level with fewer units has wider panels. It was not opened in an outside IFC viewer.

Checked: 300 panels, all 300 linked by GUID (89 / 110 / 101 in blocks A / B / C, the same as `panels.csv`). An independent Python decoder of the IFC GlobalIds matches every panel's GUID, name, unit ID and panel type. Every `#` reference in the file points at a real line. Screens checked in Chrome (light) and headless Edge (dark, and the item page): filter, view links, hover outline and click-through work.

### Interactive 3D viewer (WebAssembly)

Once `build-viewer.ps1` has run, the 3D card becomes a viewer you can turn, like the model viewers in BIM tools: the model sits in the middle of the card and answers the mouse. It is written in Rust too (the `viewer/` crate), compiled to **WebAssembly** so it runs inside the browser, and it draws with **WebGL**. If the viewer isn't built, the dashboard keeps the SVG views above.

| Do | How |
|---|---|
| On a touch screen | one finger turns, two fingers move and zoom; tap to select, hold to add, tap twice to fly to it |
| Turn the model | drag with the left button |
| Pan | right-drag, or Shift + drag |
| Zoom | mouse wheel: towards what is under the mouse, or the middle of the picture when that is empty |
| Select a panel | click it: the side panel shows its name, block, level, stage and every column of its row, with a link to its item page. Its name stays pinned above it |
| Select more | Ctrl+click adds or removes a panel; the side panel then shows the values they share. Esc clears |
| Select by value | click a value in the side panel (say block `A`) to select every panel with it; Ctrl+click adds |
| Fly to the selection | double-click, or **Focus** |
| Views | **Home**, **Fit**, **Top**, **South**, **East**, **North**, **West**; **Perspective / Orthographic**; or click a face of the **view cube** in the corner, which turns with the camera |
| Display | **Shaded**, **Wireframe** (edges only), **X-ray** (all see-through except the selection), **Hologram** (glowing lines on black, see below), **Grid** (5 m ground grid) |
| Hologram | solid cyan block = done, tinted gold glass = on its way, thin blue glass with an outline = still to come. Edges that lie closer together than the screen can show (railings, window frames from afar) are dimmed, so nothing burns out to white, and they come back as you zoom in; a selected part turns into a solid white block, with a ring that shows the share done. It builds up from the ground when switched on. Press **Play**: the model turns slowly, a part lights up gold when it is started and flies to its place when it gets done. A stage picked in the strip shows in its own colour. The studio remembers the choice. With "reduce motion" set in the system it stays still |
| Colour by | the menu, or the small square beside a property name: colours the model by any column with 2-30 values. Numbers (level, height) go light to dark in one blue; other values sorted by count, the three biggest get blue, orange and aqua and the rest share a grey (on a model every colour touches every other, and only three stay apart for colour-blind readers). The legend shows counts; hover an entry to see only its panels, click to select them |
| Isolate / hide | **Isolate** shows only the selection, **Hide** hides it, **Show all** brings everything back |
| Section by level | the **Levels** slider shows only the lowest N levels |
| Blocks | one tick box per block |
| Slicers | panels outside the filter become see-through ghosts and can't be clicked |

How it works:
1. `serve` reads `model.ifc` with the same parser, joins each element to its item by GUID, and writes everything the viewer needs (corners, stage colour group, properties, link) into the page as JSON, with every repeated word written once (`viewer/src/pack.rs`).
2. The browser loads `viewer.js`, a small loader that `wasm-bindgen` writes, and `viewer_bg.wasm`, the compiled Rust. `serve` sends only these two files, from `viewer/pkg`.
3. `viewer/src/math.rs` holds the orbit camera, the 4×4 matrices (perspective and orthographic) and "which box does the mouse ray hit". `scene.rs` decides what is shown, hidden, cut, selected and coloured, and turns it into triangles and lines. `cube.rs` places the view cube's faces (a CSS `matrix3d` per face, from the camera). `panels.rs` writes the HTML of the side panel and legend. All four are plain Rust with tests (`cargo test -p viewer`); `web.rs` is the WebGL, mouse and keyboard part.
4. Colours come from the page's CSS, so the viewer matches light and dark mode. It draws only when something changes, not in a loop.

Checked in Chrome: colour by panel type (4 values: 3 colours + grey) and by level (8 blues in order); legend hover shows level 5 only; clicking block `A` in the side panel selects 89 panels; a legend click selects 67; Ctrl+click, Esc, x-ray, wireframe, grid and the cube's south face work. Earlier checks: the model opens centred; drag, wheel, Shift-drag and right-drag change the camera; clicking A-L05-0080 shows its properties; isolate, hide, show all, top view, orthographic, the level slider ("up to Level 4") and the block boxes work; block A with levels 3 and 4 lights those bands with the rest as ghosts; item 107 opens focused on its orange panel. Realistic panels: checked in Chrome (frames, glass and doors show; clicking a part selects its panel) and in headless Edge dark (item 107, a door unit). Dark mode checked in headless Edge. Not checked: touch screens, and Firefox or Safari.

## Large projects

Tried on a made-up project of 13,000 parts, 90,000 stage changes and a model of 1.1 million triangles, old and new version side by side on one laptop, with the optimised build (`cargo run --release -- serve`):

| | Before | Now |
|---|---|---|
| The studio page, from the server | about 5.5 s | about 0.4 s |
| Its size | 12.1 MB | 2.6 MB |
| One day of the timeline (Play) | about 2 s | about 0.2 s |

The first page after the program starts takes longer (about 1.5 s here), because the files are read then. How it stays quick:

1. **Files are read once** (`src/kept.rs`). A table stays in memory until its file's time or size changes, so a saved file still shows at the next look. A file changed less than two seconds ago is read but not kept. SQLite files are read every time.
2. **Words are sent once** (`viewer/src/pack.rs`). The page holds one list of words, and the parts point into it by number, as Power BI's columns do inside.
3. **First dates are worked out once** per page and shared by the charts that need them (`kpi::FirstDates`).
4. **The model stays in the browser.** `/model.bin` has a tag, so a reload fetches it only when the model changed. A project just opened is read in the background at once.
5. **Under the mouse, only two parts are redrawn** (the one left and the one entered), not the whole model.

The numbers are the same as before: every compared page and timeline day, and all files `build` writes, match the earlier version.

## 3D model (glTF)

glTF is the common file format for 3D on the web: Sketchfab, Blender, three.js and many BIM exporters write it. `generate --dataset facade` also writes `output/facade/model.glb`, the same model as glTF (one node and mesh per panel, a solid and a glass material), and `configs/facade-gltf.toml` is the façade config pointed at it:

```powershell
cargo run -- model --config configs/facade-gltf.toml   # 300 elements, 300 linked
cargo run -- serve --config configs/facade-gltf.toml
```

How it works (`src/gltf.rs`, no extra library):

1. **Reading.** A `.glb` is a 12-byte header, a JSON chunk that describes the model and a BIN chunk of numbers; the JSON points into the numbers through *accessors* (type and count) and *buffer views* (which bytes). A `.gltf` is the JSON alone, with its numbers in a `.bin` file next to it (only files in the model's folder are read) or built in as base64. The node tree is walked with each node's placement (a matrix, or translation × rotation × scale), and glTF's Y-up is turned into this tool's Z-up.
2. **Elements and links.** glTF has no building elements, so each node with triangles becomes one element. It links to an item through a key in its `extras`: `guid` (hex), `GlobalId` (IFC's 22 characters) or `UniqueId` (Revit), and otherwise its name. `building`, `storey` and `IfcType` in the extras fill the blocks, levels and type. Materials that are blended and see-through (alpha below 0.9) count as glass.
3. **In the dashboard.** The page carries each element's bounding box (so the SVG views, levels and blocks work as before), and the viewer fetches the triangles separately as binary (`/model.bin`), then swaps them in. Clicking tests the real triangles. Edges are drawn where faces meet at more than 30° or where a face has no neighbour, so the diagonals that split flat faces don't show. Triangles are lit from both sides, because files from other tools don't always face them outwards.
4. **Refused, with a reason:** files that need compression extensions (Draco, meshopt, quantization); points and lines are left out.

What glTF gives and doesn't: any shape (curves, real meshes from Blender or SketchUp) and files from many tools; but no building structure and no standard ID, so the link only works when the file carries a key per element (as stageflow's own `model.glb` does) or element names match the items. A scene made only to look at, like a Sketchfab download, opens as a picture: its parts show as "No matching item". Checked in Chrome: the glTF version opens like the IFC one, a click selected B-L04-0023 (a door unit) by its triangles, wireframe shows the panel outlines, and block A level 3 lights that band with the rest as ghosts. Not checked: a file from another tool (none was downloaded), and the file in an outside glTF validator.

## Any model on its own (`view`)

In the browser: **View a model** on the projects page. Choose a file or paste its path; the model is kept in memory until another one is opened or the program stops, and nothing is written. From the command line:

```powershell
cargo run --release -- view path\to\model.ifc        # or .glb / .gltf; --port N, --check
```

`view` opens any IFC or glTF model in the 3D viewer without progress data: every element with the properties the model holds (property sets, quantities, its type), coloured by IFC type, with storeys on the level slider. `--check` only prints what the model holds and what could not be drawn. The model is read once when it starts (a large model takes a few seconds; use `--release`), it serves on 127.0.0.1 only, and nothing is written anywhere.

What the IFC reader draws (`src/ifc_shapes.rs`), for models from Revit, ArchiCAD, Tekla and the like:

- IFC2X3 and IFC4; lengths in millimetres, centimetres or feet, angles in degrees or radians
- extrusions of any outline: rectangles, circles, steel sections (I, L, U, T, C, Z), and free outlines of lines and arcs, with holes (cut into triangles by "ear clipping", with each hole joined to the outside first)
- shared shapes: a shape stored once (`IfcRepresentationMap`) and placed many times (`IfcMappedItem`), with position, rotation, mirroring and scale; each is cut into triangles once and copied
- faceted solids and surface models, faces with holes; IFC4 triangle and polygon meshes; outlines turned around an axis
- only the "Body" shapes when there are any, not plan symbols or axis lines; glass from see-through surface styles

Not drawn (counted and reported, never guessed): curved NURBS surfaces and swept pipes. Openings are not cut out of walls, and a solid cut by another is drawn uncut.

## Power BI → Rust

| Power BI part | stageflow |
|---|---|
| API source | `generate` (synthetic CSV) |
| A table that numbers the stages | `[stages] order` in the config |
| Power Query: latest stage per unit, merge to Units | `build` → `items_current.csv` |
| DAX measures (total, done, % done, days from first to last stage) | `kpi.rs`, `kpi_summary` table |
| (not in the report) | stuck items, bottleneck stage, days to solve issues |
| Slicers / filter context | `--filter`, `values` (`filter.rs`) |
| Report page, visuals, slicers | `serve` (`web.rs`, `chart.rs`) |
| Date table, running totals, drill-through | `timeline.rs`, `/item` page |
| Incremental refresh, refresh history | `build --incremental` (`incremental.rs`), `load_log.csv` |
| 3D model visual, coloured by status | `model.ifc`, 3D card and item page (`ifc.rs`, `view3d.rs`) |
| Model viewer (turn, select, properties, isolate, section) | `viewer/` crate, Rust compiled to WebAssembly |

## Folder

```
stageflow/
  Cargo.toml, rust-toolchain.toml   project and toolchain settings
  src/        the Rust code (one file per step)
  configs/    one config file per dataset (the examples)
  projects/   projects made on the setup page: your own data (keep it private)
  samples/    small synthetic files to try the setup page with
  output/     generated data and build results (not committed)
  docs/       START-HERE.md for working on it, PLAN.md, the milestone plan and log (kept out of Git)
  .vscode/    the buttons for VS Code
  publish.ps1 makes the finished copy in ../stageflow-app
  make_installer.ps1  makes one setup file to give to other people (installer/ has its recipe)
  viewer/     the 3D viewer crate (Rust -> WebAssembly); viewer/pkg is built by build-viewer.ps1
```

## An installer for other people

`.\make_installer.ps1` tests, builds and packs `dist\stageflow-setup-<version>.exe` (about 8 MB) with [Inno Setup 6](https://jrsoftware.org/isinfo.php). It installs for one Windows user without an administrator password, adds the icons and an entry under installed apps, updates an older version, and keeps the user's `projects` folder when it is removed. The examples are made fresh, and `projects` is never packed. `installer\try.ps1` tries all of that in a folder of its own (on a computer where stageflow is not installed).

The program needs nothing else on the other computer: Microsoft's C runtime is built in (`.cargo/config.toml`), and when port 3000 is taken by another program it uses the next free one. The licences of the open-source parts go along as `THIRD-PARTY.txt`. The setup file is not signed, so Windows warns about an unknown publisher.

## The public showcase

`stageflow showcase` is the version that may stand on a public web page. Its front page presents the idea (what a report tool and a design tool can do on one screen, and how it was made with AI), and four examples can be tried: the office, its brackets, the steel frame and the batches. It only has pages to look at: no uploads, no setup, no connections. Each project has its own address (`/p/office/studio`), so visitors never change each other's view and a link can be shared.

```
cargo run -- showcase          # on this computer: http://127.0.0.1:3000
```

The `Dockerfile` builds it for a web host (Vercel, Render or any other that takes one): it compiles the program and the viewer, makes the example data with `generate`, and listens on `PORT` (80 if there is none). `.dockerignore` and `.vercelignore` list the few files that may be sent; everything else in the folder stays here. The container itself has not been built yet: there is no Docker on the computer it was written on.

## Status

- Milestone 28: phone and tablet sizes, and the 3D model turns, slides and zooms with fingers. Done.
- Milestone 29: a read-only showcase for a public web page, with a front page about the idea. Public at https://om-stageflow.vercel.app. Done.
- Milestone 27: an installer to give to other people. Done.
- Milestone 0: stage list as a Rust `enum`. Done.
- Milestone 1: synthetic data generator. Done.
- Milestone 2: config file, generic tables, current stage per item, two datasets. Done.
- Milestone 3: KPI measures with tests, Parquet output, realistic synthetic data. Done.
- Milestone 4: filters (slicers), `values`, clap command line. Done.
- Milestone 5: local web dashboard (`serve`): KPI cards, 4 SVG charts, tables, checkbox slicers. Done.
- Milestone 6: timeline (weekly started/done, throughput), item drill-through page, `timeline --item`. Done.
- Milestone 7: incremental load with a watermark and a refresh window, load log, `generate --until`. Done.
- Milestone 8: synthetic IFC4 model, a STEP reader, and a 3D SVG view coloured by stage that follows the slicers. Done.
- Milestone 8b: interactive 3D viewer in Rust compiled to WebAssembly (WebGL): orbit, pan, zoom, select with properties, isolate, hide, level section, blocks, ghosts for the filter; then view cube, multi-select, select by value, colour by any column with a legend, shaded / wireframe / x-ray, ground grid, pinned label. Done.
- Milestone 8c: glTF models (`.glb` / `.gltf`): written from the synthetic model, read with linking by extras or name, drawn as real triangles. Done.
- Milestone 9: SQLite as a data source (`[source]` with SQL queries); `generate` writes a test database. Done.
- Milestone 17 (visuals and space): a chart shelf with six visuals, a forecast, a list of what is not moving, and layouts that use the whole window without crowding it. Done.
- Milestone 16 (use and connections): the studio fits one screen and answers every click in place; databases and APIs are connected from the browser; CSV files from any country's Excel, workbooks with several sheets, dates with times and time zones; connections that fail, wait and recover well. Done.
- Milestone 15 (test scenes): three synthetic projects (modular homes, a steel frame, a pod factory) with Excel, PostgreSQL, SQLite, CSV and a live API mixed in one config, IFC and glTF models linked by Tag, name and GlobalId; fixes found on the way. Done.
- Milestone 14 (stage 3: connectors): web APIs (JSON, paging, headers), PostgreSQL and SQL Server, secrets from environment variables, cached copies with scheduled and manual refresh, and a synthetic API to try it on. Done (PostgreSQL and SQL Server tried on local servers).
- Milestone 13 (stage 2: data model): more tables linked by matching values, per-item measures on the model, and a model link by any element property. Done.
- Milestone 12 (stage 1 of the studio): one-screen studio with a data pane, the model, KPIs and charts, and a timeline that replays progress on the model day by day. Done.
- Milestone 26: "View a model" in the browser; a published copy uses its own 3D viewer files; a part that fills the picture (the ground) no longer flashes under the mouse; the wheel zooms to the mouse; the hologram is more solid and no longer too bright on detailed models. Done.
- Milestone 25: easier to start and to work on: practice files, a better stage order guess, VS Code tasks, a published copy. Done.
- Milestone 24: large projects open about ten times faster. Done.
- Milestone 23: the watched folder. Done.
- Milestone 22: section and measure. Done.
- Milestone 21: the 3D view, the model alone on the whole screen with every control around it. Done.
- Milestone 20: one building as the first example, with floors, a lift core and roof terraces. Done.
- Milestone 19: a hologram display for the 3D model; Play shows the parts flying into place as they get done. Done.
- Milestone 18: a colour per stage everywhere, a stage strip that drives the model, pages and a context model, façade brackets. Done.
- Milestone 11: "Get data": a projects page and four setup steps in the browser that guess the columns, the date format, the stage order and the model link, and write the config; Excel files; ID columns named differently per file; any date format. Done.
- Milestone 10: real IFC models from design tools (shared shapes, outlines with holes and arcs, solids, meshes, units, property sets) and `stageflow view` for any model on its own. Done.
