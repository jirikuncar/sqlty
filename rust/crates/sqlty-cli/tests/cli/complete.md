# Complete

`sqlty complete FILE:LINE:COL` lists the names that complete at a cursor, one per line:
the label, its kind, the detail and the SQL type, separated by tabs.

```console
$ sqlty complete q.py:1:36
orders	table	public	

$ sqlty complete q.py:2:32
id	column	active_users	INT
icu_unicode_version	function	icu_unicode_version() -> text	
inet_client_addr	function	inet_client_addr() -> inet	
inet_client_port	function	inet_client_port() -> integer	
inet_merge	function	inet_merge(inet, inet) -> cidr	
inet_same_family	function	inet_same_family(inet, inet) -> boolean	
inet_server_addr	function	inet_server_addr() -> inet	
inet_server_port	function	inet_server_port() -> integer	
initcap	function	initcap(text) -> text	
isclosed	function	isclosed(path) -> boolean	
isempty	function	isempty(anyrange) -> boolean (+1 more)	
isfinite	function	isfinite(date) -> boolean (+2 more)	
isopen	function	isopen(path) -> boolean	

$ sqlty complete q.py:3:70
recent	cte		

$ sqlty complete q.py:4:45
users ON users.id = orders.user_id	join	public	
users	table	public	

$ sqlty complete q.py:6:34
active_users	view	public	

$ sqlty complete results.py:1:61
ident	result	id AS ident	INT
id	column	orders	INT
user_id	column	orders	INT

$ sqlty complete q.py:1:36 q.py
orders	table	public	

```

## Columns count characters

The cursor is in characters, so the `é` before it takes one column, and `--json` gives the
span the completion replaces in the same unit.

```console
$ sqlty complete q.py:5:32
name	column	users	TEXT

$ sqlty complete --json q.py:5:32
{"start":{"line":5,"column":30},"end":{"line":5,"column":32},"incomplete":false,"items":[{"label":"name","kind":"column","detail":"users","sql_type":"TEXT","nullable":true}]}

$ sqlty complete --json q.py:1:1
null

```

## Keywords

A clause skeleton's detail is its snippet, with a line break written `\n`, so each item
stays on one line.

```console
$ sqlty complete keywords.py:1:14
WITH … AS (…)	keyword	WITH ${1:name} AS (/n    ${2}/n)	

```

## Inside a string

Inside a string compared with a column, the strings the column holds complete.

```console
$ sqlty complete values.py:1:50
open	value		

```

## A cursor past the text

A column past the end of its line stops at the line break, and a line past the last is the
last; line 0 and an empty file have nothing to complete.

```console
$ sqlty complete q.py:1:99
$ sqlty complete wide.py:2:99
orders	table	public	

$ sqlty complete multi.py:99:9
orders	table	public	

$ sqlty complete q.py:0:0
$ sqlty complete empty.py:1:1

```

## Errors

```console
$ sqlty complete app.py:12
? 2
error: invalid value 'app.py:12' for '<FILE:LINE:COL>': expected FILE:LINE:COL, got 'app.py:12'

For more information, try '--help'.

$ sqlty complete :1:2
? 2
error: invalid value ':1:2' for '<FILE:LINE:COL>': expected FILE:LINE:COL, got ':1:2'

For more information, try '--help'.

$ sqlty complete app.py:a:2
? 2
error: invalid value 'app.py:a:2' for '<FILE:LINE:COL>': expected FILE:LINE:COL, got 'app.py:a:2'

For more information, try '--help'.

$ sqlty complete app.py:1:+2
? 2
error: invalid value 'app.py:1:+2' for '<FILE:LINE:COL>': expected FILE:LINE:COL, got 'app.py:1:+2'

For more information, try '--help'.

$ sqlty complete C:/app.py:12:30
? 2
sqlty: error: C:/app.py: no such file

$ sqlty complete .:1:1
? 2
sqlty: error: .: no such file

$ sqlty complete schema.sql:1:1
? 2
sqlty: error: schema.sql: not a Python file sqlty reads

```
