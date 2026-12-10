CREATE TABLE users (
    id BIGSERIAL PRIMARY KEY,
    email TEXT NOT NULL UNIQUE,
    name TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE posts (
    id BIGSERIAL PRIMARY KEY,
    user_id BIGINT NOT NULL REFERENCES users (id),
    title TEXT NOT NULL
);

CREATE TABLE kinds (
    small SMALLINT NOT NULL,
    regular INTEGER NOT NULL,
    flag BOOLEAN NOT NULL,
    ratio DOUBLE PRECISION NOT NULL,
    approx REAL NOT NULL,
    price NUMERIC(10, 2) NOT NULL,
    born DATE NOT NULL,
    token UUID NOT NULL,
    raw BYTEA NOT NULL,
    code VARCHAR(20) NOT NULL,
    tags TEXT[] NOT NULL,
    doc JSONB NOT NULL
);

CREATE TYPE mood AS ENUM ('sad', 'ok');

CREATE TABLE extras (
    feeling mood NOT NULL,
    span INTERVAL NOT NULL,
    addr INET NOT NULL,
    mac MACADDR NOT NULL,
    ref OID NOT NULL,
    cost NUMERIC NOT NULL
);

CREATE TYPE address AS (street TEXT, zip INTEGER);
CREATE TYPE person AS (name TEXT, home address);
CREATE DOMAIN label AS TEXT NOT NULL;
CREATE TYPE tag AS (name label, note TEXT);
CREATE TABLE tagged (tag tag NOT NULL);
CREATE TYPE l3 AS (n TEXT);
CREATE TYPE l2 AS (z l3);
CREATE TYPE l1 AS (y l2[]);
CREATE TABLE deep (d l1[] NOT NULL);

CREATE TABLE contacts (
    id BIGINT NOT NULL,
    home address NOT NULL,
    work address,
    past address[] NOT NULL,
    who person NOT NULL
);
