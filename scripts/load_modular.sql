-- Milestone 15 test scene "modular": the module stage history in PostgreSQL.
-- (The modules themselves stay in Excel, the inspections come from the demo API.)
--   psql -h 127.0.0.1 -p 5433 -U stageflow -d modular -f scripts/load_modular.sql
DROP TABLE IF EXISTS module_progress;
CREATE TABLE module_progress (progress_id integer PRIMARY KEY, module text NOT NULL, step text NOT NULL, completed date NOT NULL);
\copy module_progress FROM 'output/modular/module_progress.csv' WITH (FORMAT csv, HEADER true)
CREATE INDEX ON module_progress (module);
SELECT count(*) AS steps, count(DISTINCT module) AS modules, max(completed) AS last_step FROM module_progress;
