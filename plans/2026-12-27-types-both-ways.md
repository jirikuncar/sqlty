# Map a type from either end of a foreign key

Requirement: `r[config.types.referenced]`. Today an entry on `orders.customer_id` types that
column alone; `customers.id` and its other foreign keys need an entry of their own.

- **Where:** `sqlty-sql` `catalog/linked.rs`. After the entries are followed down as today, each
  one on a foreign key column climbs to the referenced columns that have no type yet, in
  configuration order, and those are followed down in turn. `TypeOverrides` keeps the order of
  its column entries. No host code changes, so every host agrees.
- **Cost:** nothing per query; at schema load, linear in the foreign keys. Measure the load of
  4,000 tables with one entry against main, with and without views, and `make bench-ab`.
- **Changes for existing configurations:** an entry on a foreign key column now also types the
  referenced column, whatever type it names. An entry on that column restores the old type.
- **Out of scope:** tying a type by its first use in Python; generating `NewType`s.
