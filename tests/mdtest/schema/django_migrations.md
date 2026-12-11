# Django migrations

<!-- mdtest:xfail planned: r[sql.schema.django] -->

A `schema` entry that names `.py` files reads them as Django migrations, without importing
them: the tables are those `manage.py migrate` creates. The expected columns of the first
section are those of `pg_dump --schema-only` after `migrate` on PostgreSQL 16 with Django
6.1.4, except those sqlty leaves unknown.

## Two apps

```toml
[tool.sqlty]
dialect = "postgres"
schema = [
    "shop/migrations/0001_initial.py",
    "shop/migrations/0002_base_child_node.py",
    "shop/migrations/0003_rename_name_customer_full_name.py",
    "shop/migrations/0004_later.py",
    "hr/migrations/0001_initial.py",
]
```

`shop/migrations/0001_initial.py`:

```py
import django.db.models.deletion
from django.db import migrations, models


class Migration(migrations.Migration):

    initial = True

    dependencies = []

    operations = [
        migrations.CreateModel(
            name="Customer",
            fields=[
                ("id", models.BigAutoField(auto_created=True, primary_key=True, serialize=False, verbose_name="ID")),
                ("email", models.EmailField(max_length=254, unique=True)),
                ("name", models.CharField(max_length=100, null=True)),
            ],
        ),
        migrations.CreateModel(
            name="Tag",
            fields=[
                ("id", models.BigAutoField(auto_created=True, primary_key=True, serialize=False, verbose_name="ID")),
                ("label", models.SlugField()),
            ],
        ),
        migrations.CreateModel(
            name="Order",
            fields=[
                ("id", models.BigAutoField(auto_created=True, primary_key=True, serialize=False, verbose_name="ID")),
                ("total", models.DecimalField(decimal_places=2, max_digits=10)),
                ("created", models.DateTimeField(auto_now_add=True)),
                ("customer", models.ForeignKey(on_delete=django.db.models.deletion.CASCADE, to="shop.customer")),
                ("tags", models.ManyToManyField(to="shop.tag")),
            ],
        ),
    ]
```

`shop/migrations/0002_base_child_node.py`:

```py
import django.db.models.deletion
from django.conf import settings
from django.db import migrations, models


class Migration(migrations.Migration):

    dependencies = [
        ("shop", "0001_initial"),
        migrations.swappable_dependency(settings.AUTH_USER_MODEL),
    ]

    operations = [
        migrations.CreateModel(
            name="Base",
            fields=[
                ("id", models.BigAutoField(auto_created=True, primary_key=True, serialize=False, verbose_name="ID")),
                ("code", models.UUIDField()),
            ],
            options={"db_table": "base_things"},
        ),
        migrations.CreateModel(
            name="Child",
            fields=[
                ("base_ptr", models.OneToOneField(auto_created=True, on_delete=django.db.models.deletion.CASCADE, parent_link=True, primary_key=True, serialize=False, to="shop.base")),
                ("extra", models.JSONField(null=True)),
            ],
            bases=("shop.base",),
        ),
        migrations.CreateModel(
            name="Node",
            fields=[
                ("id", models.BigAutoField(auto_created=True, primary_key=True, serialize=False, verbose_name="ID")),
                ("flag", models.BooleanField(default=False)),
                ("n", models.PositiveIntegerField()),
                ("dur", models.DurationField()),
                ("f", models.FloatField()),
                ("links", models.ManyToManyField(related_name="linked", to="shop.node")),
                ("owner", models.ForeignKey(on_delete=django.db.models.deletion.CASCADE, to=settings.AUTH_USER_MODEL)),
                ("parent", models.ForeignKey(db_column="parent", null=True, on_delete=django.db.models.deletion.CASCADE, to="shop.node")),
            ],
        ),
    ]
```

`shop/migrations/0003_rename_name_customer_full_name.py`:

```py
from django.db import migrations


class Migration(migrations.Migration):

    dependencies = [("shop", "0002_base_child_node")]

    operations = [
        migrations.RenameField(model_name="customer", old_name="name", new_name="full_name"),
    ]
```

`shop/migrations/0004_later.py`:

```py
import shop.fields
from django.db import migrations, models


class Migration(migrations.Migration):

    dependencies = [("shop", "0003_rename_name_customer_full_name")]

    operations = [
        migrations.AddField(model_name="customer", name="age", field=models.SmallIntegerField(null=True)),
        migrations.AlterField(
            model_name="customer",
            name="full_name",
            field=models.TextField(default=""),
            preserve_default=False,
        ),
        migrations.RemoveField(model_name="node", name="dur"),
        migrations.RenameModel(old_name="Tag", new_name="Label"),
        migrations.AlterModelTable(name="node", table="nodes"),
        migrations.DeleteModel(name="Child"),
        migrations.AddField(model_name="order", name="tip", field=shop.fields.MoneyField(null=True)),
        migrations.AddField(
            model_name="order",
            name="ref",
            field=models.CharField(max_length=20, db_column="reference", default="x"),
            preserve_default=False,
        ),
        migrations.RunSQL(
            "CREATE VIEW big_orders AS SELECT id, total FROM shop_order WHERE total > 100",
            reverse_sql="DROP VIEW big_orders",
        ),
        migrations.SeparateDatabaseAndState(
            database_operations=[
                migrations.RunSQL("ALTER TABLE shop_customer ADD COLUMN legacy boolean"),
            ],
            state_operations=[],
        ),
        migrations.RunPython(migrations.RunPython.noop, migrations.RunPython.noop),
    ]
```

`hr/migrations/0001_initial.py`:

```py
import django.db.models.deletion
from django.conf import settings
from django.db import migrations, models


class Migration(migrations.Migration):

    initial = True

    dependencies = [
        ("shop", "0004_later"),
        migrations.swappable_dependency(settings.AUTH_USER_MODEL),
    ]

    operations = [
        migrations.CreateModel(
            name="Employee",
            fields=[
                ("id", models.AutoField(auto_created=True, primary_key=True, serialize=False, verbose_name="ID")),
                ("badge", models.UUIDField()),
                ("customer", models.OneToOneField(null=True, on_delete=django.db.models.deletion.SET_NULL, to="shop.customer")),
                ("user", models.ForeignKey(on_delete=django.db.models.deletion.CASCADE, to=settings.AUTH_USER_MODEL)),
                ("labels", models.ManyToManyField(to="shop.label")),
                ("tags", models.JSONField(default=list)),
                ("score", models.FloatField()),
            ],
            options={"db_table": "employees"},
        ),
    ]
```

### Tables and columns

The table is `<app>_<model>` or `db_table`, the app being the directory that holds
`migrations/`. A column is the field name or `db_column`, with `_id` added for a relation, typed
as the target's primary key. `null=True` makes it nullable. Later operations rename, retype,
add and drop, and a `ManyToManyField` adds its table, which follows renames of its model.

```sql
SELECT * FROM shop_customer
-- columns: id: int (BIGINT)
-- columns: email: str (VARCHAR(254))
-- columns: full_name: str (TEXT)
-- columns: age: int | None (SMALLINT)
-- columns: legacy: bool | None (BOOLEAN)

SELECT id, total, created, customer_id, reference FROM shop_order
-- columns: id: int (BIGINT)
-- columns: total: decimal.Decimal (DECIMAL(10, 2))
-- columns: created: datetime.datetime (TIMESTAMPTZ)
-- columns: customer_id: int (BIGINT)
-- columns: reference: str (VARCHAR(20))

SELECT * FROM shop_label
-- columns: id: int (BIGINT)
-- columns: label: str (VARCHAR(50))

SELECT * FROM shop_order_tags
-- columns: id: int (BIGINT)
-- columns: order_id: int (BIGINT)
-- columns: label_id: int (BIGINT)

SELECT id, flag, n, f, parent FROM nodes
-- columns: id: int (BIGINT)
-- columns: flag: bool (BOOLEAN)
-- columns: n: int (INT)
-- columns: f: float (DOUBLE)
-- columns: parent: int | None (BIGINT)

SELECT * FROM nodes_links
-- columns: id: int (BIGINT)
-- columns: from_node_id: int (BIGINT)
-- columns: to_node_id: int (BIGINT)

SELECT * FROM base_things
-- columns: id: int (BIGINT)
-- columns: code: uuid.UUID (UUID)

SELECT id, badge, customer_id, tags, score FROM employees
-- columns: id: int (INT)
-- columns: badge: uuid.UUID (UUID)
-- columns: customer_id: int | None (BIGINT)
-- columns: tags: typing.Any (JSONB)
-- columns: score: float (DOUBLE)

SELECT * FROM employees_labels
-- columns: id: int (BIGINT)
-- columns: employee_id: int (INT)
-- columns: label_id: int (BIGINT)
```

### `RunSQL` is read as schema

```sql
SELECT * FROM big_orders
-- columns: id: int (BIGINT)
-- columns: total: decimal.Decimal (DECIMAL(10, 2))
```

### Gone and unknown

A deleted or renamed model, a renamed or removed field, are gone. A field class sqlty does not
know, and a relation to a model no listed migration creates, such as
`settings.AUTH_USER_MODEL`, are columns of unknown type.

```python
from sqlty import SQL

# error: [unknown-column] "column `name` does not exist in `shop_customer`"
a = SQL[tuple[str]]("--sql\nSELECT name FROM shop_customer")
# error: [unknown-table] "shop_tag"
b = SQL[tuple[int]]("--sql\nSELECT id FROM shop_tag")
# error: [unknown-table] "shop_child"
c = SQL[tuple[int]]("--sql\nSELECT base_ptr_id FROM shop_child")
# error: [unknown-column] "column `dur` does not exist in `nodes`"
d = SQL[tuple[int]]("--sql\nSELECT dur FROM nodes")
```

```sql
SELECT id, tip FROM shop_order
-- columns: id: int (BIGINT)
-- columns: tip: None (None)

SELECT id, owner_id FROM nodes
-- columns: id: int (BIGINT)
-- columns: owner_id: None (None)

SELECT id, user_id FROM employees
-- columns: id: int (INT)
-- columns: user_id: None (None)
```

## Squashed migrations

A migration that `replaces` others stands for them; listing both applies the operations once.

```toml
[tool.sqlty]
dialect = "postgres"
schema = [
    "shop/migrations/0001_initial.py",
    "shop/migrations/0002_price.py",
    "shop/migrations/0001_squashed_0002_price.py",
]
```

`shop/migrations/0001_initial.py`:

```py
from django.db import migrations, models


class Migration(migrations.Migration):
    initial = True
    operations = [
        migrations.CreateModel(name="Item", fields=[("id", models.AutoField(primary_key=True)), ("name", models.TextField())]),
    ]
```

`shop/migrations/0002_price.py`:

```py
from django.db import migrations, models


class Migration(migrations.Migration):
    dependencies = [("shop", "0001_initial")]
    operations = [
        migrations.AddField(model_name="item", name="price", field=models.IntegerField(null=True)),
    ]
```

`shop/migrations/0001_squashed_0002_price.py`:

```py
from django.db import migrations, models


class Migration(migrations.Migration):
    replaces = [("shop", "0001_initial"), ("shop", "0002_price")]
    initial = True
    operations = [
        migrations.CreateModel(
            name="Item",
            fields=[("id", models.AutoField(primary_key=True)), ("name", models.TextField()), ("price", models.IntegerField(null=True))],
        ),
    ]
```

```sql
SELECT * FROM shop_item
-- columns: id: int (INT)
-- columns: name: str (TEXT)
-- columns: price: int | None (INT)
```

## A model moved between apps

`SeparateDatabaseAndState` changes the models by its `state_operations` and the database only
by the `RunSQL` of its `database_operations`, so a model moved to another app keeps its table.

```toml
[tool.sqlty]
dialect = "postgres"
schema = [
    "inventory/migrations/0001_initial.py",
    "inventory/migrations/0002_move_item.py",
    "store/migrations/0001_initial.py",
    "store/migrations/0002_item_price.py",
]
```

`inventory/migrations/0001_initial.py`:

```py
from django.db import migrations, models


class Migration(migrations.Migration):
    initial = True
    operations = [
        migrations.CreateModel(name="Item", fields=[("id", models.BigAutoField(primary_key=True)), ("name", models.TextField())]),
    ]
```

`store/migrations/0001_initial.py`:

```py
from django.db import migrations, models


class Migration(migrations.Migration):
    initial = True
    dependencies = [("inventory", "0001_initial")]
    operations = [
        migrations.SeparateDatabaseAndState(
            state_operations=[
                migrations.CreateModel(
                    name="Item",
                    fields=[("id", models.BigAutoField(primary_key=True)), ("name", models.TextField())],
                    options={"db_table": "inventory_item"},
                ),
            ],
        ),
    ]
```

`inventory/migrations/0002_move_item.py`:

```py
from django.db import migrations


class Migration(migrations.Migration):
    dependencies = [("inventory", "0001_initial"), ("store", "0001_initial")]
    operations = [
        migrations.SeparateDatabaseAndState(state_operations=[migrations.DeleteModel(name="Item")]),
    ]
```

`store/migrations/0002_item_price.py`:

```py
from django.db import migrations, models


class Migration(migrations.Migration):
    dependencies = [("store", "0001_initial")]
    operations = [
        migrations.AddField(model_name="item", name="price", field=models.IntegerField(null=True)),
    ]
```

```sql
SELECT * FROM inventory_item
-- columns: id: int (BIGINT)
-- columns: name: str (TEXT)
-- columns: price: int | None (INT)
```

```python
from sqlty import SQL

# error: [unknown-table] "store_item"
a = SQL[tuple[int]]("--sql\nSELECT id FROM store_item")
```

## Ordering and long names

`order_with_respect_to` adds an `_order` column, and a many-to-many table name longer than
PostgreSQL's 63 characters is shortened with a hash as Django's `truncate_name` does.

```toml
[tool.sqlty]
dialect = "postgres"
schema = ["shop/migrations/0001_initial.py"]
```

`shop/migrations/0001_initial.py`:

```py
import django.db.models.deletion
from django.db import migrations, models


class Migration(migrations.Migration):
    initial = True
    operations = [
        migrations.CreateModel(name="Item", fields=[("id", models.BigAutoField(primary_key=True))]),
        migrations.CreateModel(
            name="AVeryVeryVeryLongModelNameThatKeepsGoing",
            fields=[
                ("id", models.BigAutoField(primary_key=True)),
                ("item", models.ForeignKey(on_delete=django.db.models.deletion.CASCADE, to="shop.item")),
                ("relatedthingswithalongname", models.ManyToManyField(related_name="+", to="shop.item")),
            ],
            options={"order_with_respect_to": "item"},
        ),
    ]
```

```sql
SELECT id, item_id, _order FROM shop_averyveryverylongmodelnamethatkeepsgoing
-- columns: id: int (BIGINT)
-- columns: item_id: int (BIGINT)
-- columns: _order: int (INT)

SELECT * FROM shop_averyveryverylongmodelnamethatkeepsgoing_relatedthingsdbc1
-- columns: id: int (BIGINT)
-- columns: averyveryverylongmodelnamethatkeepsgoing_id: int (BIGINT)
-- columns: item_id: int (BIGINT)
```

## A Python file that is not a migration

A named `.py` file without a `Migration` class adds nothing to the schema.

```toml
[tool.sqlty]
dialect = "postgres"
schema = ["app/migrations/0001_initial.py", "app/migrations/__init__.py"]
```

`app/migrations/__init__.py`:

```py
```

`app/migrations/0001_initial.py`:

```py
from django.db import migrations, models


class Migration(migrations.Migration):
    operations = [migrations.CreateModel(name="Thing", fields=[("id", models.BigAutoField(primary_key=True))])]
```

```sql
SELECT * FROM app_thing
-- columns: id: int (BIGINT)
```

## Other dialects

Column types follow Django's backend for the configured dialect.

`shop/migrations/0001_initial.py`:

```py
import django.db.models.deletion
from django.db import migrations, models


class Migration(migrations.Migration):
    initial = True
    operations = [
        migrations.CreateModel(
            name="Customer",
            fields=[
                ("id", models.BigAutoField(auto_created=True, primary_key=True, serialize=False, verbose_name="ID")),
                ("email", models.EmailField(max_length=254, unique=True)),
                ("name", models.CharField(max_length=100, null=True)),
            ],
        ),
        migrations.CreateModel(
            name="Order",
            fields=[
                ("id", models.BigAutoField(auto_created=True, primary_key=True, serialize=False, verbose_name="ID")),
                ("total", models.DecimalField(decimal_places=2, max_digits=10)),
                ("created", models.DateTimeField(auto_now_add=True)),
                ("customer", models.ForeignKey(on_delete=django.db.models.deletion.CASCADE, to="shop.customer")),
            ],
        ),
    ]
```

### SQLite

On SQLite a `BigAutoField` is `integer`, a
relation to it `bigint`, as `sqlmigrate` prints with Django 6.1.4.

```toml
[tool.sqlty]
dialect = "sqlite"
schema = ["shop/migrations/0001_initial.py"]
```

```sql
SELECT * FROM shop_customer
-- columns: id: int (INT)
-- columns: email: str (VARCHAR(254))
-- columns: name: str | None (VARCHAR(100))

SELECT * FROM shop_order
-- columns: id: int (INT)
-- columns: total: float (DECIMAL)
-- columns: created: str (DATETIME)
-- columns: customer_id: int (BIGINT)
```

### MySQL

On MySQL the same migration gives Django's MySQL types.

```toml
[tool.sqlty]
dialect = "mysql"
schema = ["shop/migrations/0001_initial.py"]
```

```sql
SELECT * FROM shop_customer
-- columns: id: int (BIGINT)
-- columns: email: str (VARCHAR(254))
-- columns: name: str | None (VARCHAR(100))

SELECT * FROM shop_order
-- columns: id: int (BIGINT)
-- columns: total: decimal.Decimal (DECIMAL(10, 2))
-- columns: created: datetime.datetime (DATETIME(6))
-- columns: customer_id: int (BIGINT)
```
