CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    email TEXT NOT NULL,
    name TEXT,
    active BOOLEAN NOT NULL,
    score REAL NOT NULL,
    price NUMERIC NOT NULL,
    created_at DATETIME NOT NULL,
    avatar BLOB
);
