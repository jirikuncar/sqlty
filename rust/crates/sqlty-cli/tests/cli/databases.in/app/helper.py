from app.warehouse import fetch

fetch("SELECT kind FROM events", tuple[str])
fetch("SELECT id FROM users", tuple[int])
