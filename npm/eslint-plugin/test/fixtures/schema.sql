CREATE TYPE pet AS ENUM ('dog', 'cat', 'hamster');

CREATE TABLE users (
    id BIGINT PRIMARY KEY,
    name TEXT NOT NULL,
    email TEXT,
    balance NUMERIC(10, 2) NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    tags TEXT[] NOT NULL,
    scores NUMERIC[]
);

CREATE TABLE pets (
    id BIGINT PRIMARY KEY,
    kind pet NOT NULL,
    likes pet[],
    size TEXT CHECK (size IN ('small', 'large'))
);
