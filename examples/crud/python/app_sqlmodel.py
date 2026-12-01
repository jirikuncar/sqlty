# /// script
# requires-python = ">=3.14"
# dependencies = ["fastapi>=0.120", "psycopg[binary]>=3.3", "sqlmodel>=0.0.27", "uvicorn>=0.38"]
# ///
import datetime
import os
import sys

import uvicorn
from fastapi import FastAPI, HTTPException
from sqlalchemy import BigInteger, Column, DateTime, func
from sqlmodel import Field, Session, SQLModel, create_engine


class User(SQLModel, table=True):
    __tablename__ = "users"

    id: int | None = Field(default=None, sa_type=BigInteger, primary_key=True)
    email: str = Field(unique=True)
    name: str | None = None
    created_at: datetime.datetime | None = Field(
        default=None, sa_column=Column(DateTime(timezone=True), server_default=func.now())
    )


class NewUser(SQLModel):
    email: str
    name: str | None = None


engine = create_engine(os.environ["DATABASE_URL"].replace("postgresql://", "postgresql+psycopg://"))
app = FastAPI()


@app.get("/users/{user_id}")
def get_user(user_id: int) -> User:
    with Session(engine) as session:
        if user := session.get(User, user_id):
            return user
    raise HTTPException(404)


@app.post("/users", status_code=201)
def add_user(body: NewUser) -> User:
    with Session(engine, expire_on_commit=False) as session:
        user = User.model_validate(body)
        session.add(user)
        session.commit()
        return user


if __name__ == "__main__":
    uvicorn.run(app, port=int(sys.argv[1]), log_level="warning", access_log=False)
