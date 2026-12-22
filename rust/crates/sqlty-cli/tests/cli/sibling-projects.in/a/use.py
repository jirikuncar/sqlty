from pkg.h import fetch_all
from pkg.db import fetch

fetch_all("SELECT nope FROM t", int)
fetch("SELECT nope2 FROM t", int)
