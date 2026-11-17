# UNA fixture for the importer tests

A small UNA MariaDB database for `tests/import.rs`: `schema.sql` has the tables the importer reads, `seed.sql` has synthetic rows (invented people, text and files, nothing from a real site) for every kind of row it imports, plus some it should skip and explain, and `storage/` has the files of its photos, files and album media.

Load it into the compose file's MariaDB (`docker compose up -d --wait`) and point the tests at it. Loading again starts it over.

```bash
docker compose exec -T mariadb mariadb -uroot -proot -e "DROP DATABASE IF EXISTS una; CREATE DATABASE una; GRANT ALL ON una.* TO una"
cat crates/una-importer/tests/fixture/{schema,seed}.sql | docker compose exec -T mariadb mariadb -uuna -puna una
UNA_IMPORT_SOURCE=mysql://una:una@localhost:53306/una UNA_IMPORT_FIXTURE=1 \
  UNA_IMPORT_FILES=$PWD/crates/una-importer/tests/fixture/storage \
  cargo test -p una-importer --test import
```

CI loads it the same way and runs the whole workspace's tests with these variables.

Tests that change the source, or need one without the notifications module, import from a copy of the fixture in a database of their own (`una_scratch_<pid>_<test>`), dropped when the test ends, also when it fails. The `una` user may not create a database, so they make it, and the importer reads it, as the MariaDB's root, with the password the compose file and CI give it (`root`); no grant is left behind.

`UNA_IMPORT_FIXTURE=1` also checks that every entity imported something, except those the fixture leaves empty on purpose (listed in the test).
