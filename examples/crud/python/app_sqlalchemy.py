import datetime

from serve import DSN, serve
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

    def as_dict(self) -> dict[str, object]:
        return {
            "id": self.id,
            "email": self.email,
            "name": self.name,
            "created_at": self.created_at,
        }


engine = create_engine(DSN.replace("postgresql://", "postgresql+psycopg://"))


def get_user(user_id: int) -> dict[str, object] | None:
    with Session(engine) as session:
        user = session.get(User, user_id)
        return user.as_dict() if user else None


def add_user(email: str, name: str | None) -> dict[str, object]:
    with Session(engine, expire_on_commit=False) as session:
        user = User(email=email, name=name)
        session.add(user)
        session.commit()
        return user.as_dict()


serve(get_user, add_user)
