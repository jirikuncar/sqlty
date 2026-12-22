from app.conn import Tx


def run(tx: Tx) -> None:
    tx.execute("UPDATE users SET name = %s WHERE id = %s", ("a",))
