# /// script
# requires-python = ">=3.14"
# dependencies = ["fastapi>=0.120", "psycopg[binary]>=3.3", "sqlty>=0.9", "uvicorn>=0.38"]
# ///
import datetime
import os
import sys
from typing import TypedDict

import psycopg
import uvicorn
from fastapi import FastAPI, HTTPException
from pydantic import BaseModel

from sqlty import SQL
from sqlty.drivers.psycopg import execute


class User(TypedDict):
    id: int
    email: str
    name: str | None
    created_at: datetime.datetime


class NewUser(BaseModel):
    email: str
    name: str | None = None


get_user_query = SQL[User, tuple[int]](
    "--sql\nSELECT id, email, name, created_at FROM users WHERE id = %s"
)
add_user_query = SQL[User, tuple[str, str | None]](
    "--sql\nINSERT INTO users (email, name) VALUES (%s, %s) RETURNING id, email, name, created_at"
)

conn = psycopg.connect(os.environ["DATABASE_URL"], autocommit=True)
app = FastAPI()


@app.get("/users/{user_id}")
def get_user(user_id: int) -> User:
    if user := execute(conn, get_user_query, (user_id,)).fetchone():
        return user
    raise HTTPException(404)


@app.post("/users", status_code=201)
def add_user(body: NewUser) -> User | None:
    return execute(conn, add_user_query, (body.email, body.name)).fetchone()


if __name__ == "__main__":
    uvicorn.run(app, port=int(sys.argv[1]), log_level="warning", access_log=False)
