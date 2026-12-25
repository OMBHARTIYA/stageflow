-- Milestone 14: put the synthetic façade data into a PostgreSQL database, with real
-- column types (integers, dates, true/false), to try the postgres connector on.
-- Run from the project folder with psql, against a database you made for it:
--   psql -h 127.0.0.1 -p 5433 -U stageflow -d facade -f scripts/load_postgres.sql
DROP TABLE IF EXISTS panels, panel_steps, issues, qc_checks;
CREATE TABLE panels (panel_id integer PRIMARY KEY, name text, block text, level integer, height_m numeric(5,1),
                    panel_type text, rack text, kit text, model_guid text);
CREATE TABLE panel_steps (event_id integer PRIMARY KEY, panel_id integer REFERENCES panels, step_no integer, step text, date date);
CREATE TABLE issues (issue_id integer PRIMARY KEY, panel_id integer REFERENCES panels, category text, team text,
                     urgent boolean, opened_on date, closed_on date, closed_by text);
CREATE TABLE qc_checks (check_id integer PRIMARY KEY, panel text, checked_on date, result text, minutes integer);
\copy panels FROM 'output/facade/panels.csv' WITH (FORMAT csv, HEADER true)
\copy panel_steps FROM 'output/facade/panel_steps.csv' WITH (FORMAT csv, HEADER true)
\copy issues FROM 'output/facade/issues.csv' WITH (FORMAT csv, HEADER true)
\copy qc_checks FROM 'output/facade/qc_checks.csv' WITH (FORMAT csv, HEADER true)
SELECT (SELECT count(*) FROM panels) AS panels, (SELECT count(*) FROM panel_steps) AS events,
       (SELECT count(*) FROM issues) AS issues, (SELECT count(*) FROM qc_checks) AS qc;
