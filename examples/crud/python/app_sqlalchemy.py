# /// script
# requires-python = ">=3.14"
# dependencies = ["fastapi>=0.120", "psycopg[binary]>=3.3", "sqlalchemy>=2.0", "uvicorn>=0.38"]
# ///
import datetime
import os
import sys

import uvicorn
from fastapi import FastAPI, HTTPException
from pydantic import BaseModel, ConfigDict
from sqlalchemy import BigInteger, DateTime, create_engine, func
from sqlalchemy.orm import DeclarativeBase, Mapped, Session, mapped_column


class Base(DeclarativeBase):
    pass


class User(Base):
    __tablename__ = "users"

    id: Mapped[int] = mapped_column(BigInteger, primary_key=True)
    email: Mapped[str] = mapped_column(unique=True)
    name: Mapped[str | None]
    created_at: Mapped[datetime.datetime] = mapped_column(
        DateTime(timezone=True), server_default=func.now()
    )


class UserOut(BaseModel):
    model_config = ConfigDict(from_attributes=True)

    id: int
    email: str
    name: str | None
    created_at: datetime.datetime


class NewUser(BaseModel):
    email: str
    name: str | None = None


engine = create_engine(os.environ["DATABASE_URL"].replace("postgresql://", "postgresql+psycopg://"))
app = FastAPI()


@app.get("/users/{user_id}", response_model=UserOut)
def get_user(user_id: int) -> User:
    with Session(engine) as session:
        if user := session.get(User, user_id):
            return user
    raise HTTPException(404)


@app.post("/users", status_code=201, response_model=UserOut)
def add_user(body: NewUser) -> User:
    with Session(engine, expire_on_commit=False) as session:
        user = User(email=body.email, name=body.name)
        session.add(user)
        session.commit()
        return user


if __name__ == "__main__":
    uvicorn.run(app, port=int(sys.argv[1]), log_level="warning", access_log=False)
