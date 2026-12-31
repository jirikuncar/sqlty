-- name: ByKinds :many
SELECT kind FROM events WHERE kind = sqlc.arg(first) OR kind = @second;
