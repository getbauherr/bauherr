# Fixtures

`old.sql.gz` is a `pg_dump --inserts` of the database the TypeScript server (commit e08a3e51) built with its own migrations and `seed:e2e`: the schema `bauherr import` reads, filled with the seed's demo data (accounts at example.com and example.test, throwaway keys and password). The import tests load it once into a database `old` and copy that per test.
