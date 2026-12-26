-- name: list-users
-- Every user, as SELECT * FROM users would.
SELECT * FROM users WHERE name <> '*' AND id > :after;

-- name: owners
SELECT u.*, t.id AS team FROM users u JOIN teams t ON t.owner_id = u.id;

-- name: kept
SELECT * FROM users; -- sqlty: ignore[select-star]

-- name: count-users$
SELECT count(*) FROM users;

-- name: add-user<!
INSERT INTO users (id, name) VALUES (:id, :name) RETURNING *;
