from typing import Any, NewType

from psycopg import Connection

Tx = NewType("Tx", Connection[Any])
