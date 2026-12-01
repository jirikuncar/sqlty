import datetime

from serve import DSN, serve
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


engine = create_engine(DSN.replace("postgresql://", "postgresql+psycopg://"))


def get_user(user_id: int) -> dict[str, object] | None:
    with Session(engine) as session:
        user = session.get(User, user_id)
        return user.model_dump(mode="json") if user else None


def add_user(email: str, name: str | None) -> dict[str, object]:
    with Session(engine, expire_on_commit=False) as session:
        user = User(email=email, name=name)
        session.add(user)
        session.commit()
        return user.model_dump(mode="json")


serve(get_user, add_user)
