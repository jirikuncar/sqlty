package graph

import "github.com/jmoiron/sqlx"

type G0 struct {
	ID   int64
	Name string
	R1   *G1
	R2   *G2
	R3   *G3
	R4   *G4
	R5   *G5
	R6   *G6
	R7   *G7
	R8   *G8
}

type G1 struct {
	ID   int64
	Name string
	R0   *G0
	R2   *G2
	R3   *G3
	R4   *G4
	R5   *G5
	R6   *G6
	R7   *G7
	R8   *G8
}

type G2 struct {
	ID   int64
	Name string
	R0   *G0
	R1   *G1
	R3   *G3
	R4   *G4
	R5   *G5
	R6   *G6
	R7   *G7
	R8   *G8
}

type G3 struct {
	ID   int64
	Name string
	R0   *G0
	R1   *G1
	R2   *G2
	R4   *G4
	R5   *G5
	R6   *G6
	R7   *G7
	R8   *G8
}

type G4 struct {
	ID   int64
	Name string
	R0   *G0
	R1   *G1
	R2   *G2
	R3   *G3
	R5   *G5
	R6   *G6
	R7   *G7
	R8   *G8
}

type G5 struct {
	ID   int64
	Name string
	R0   *G0
	R1   *G1
	R2   *G2
	R3   *G3
	R4   *G4
	R6   *G6
	R7   *G7
	R8   *G8
}

type G6 struct {
	ID   int64
	Name string
	R0   *G0
	R1   *G1
	R2   *G2
	R3   *G3
	R4   *G4
	R5   *G5
	R7   *G7
	R8   *G8
}

type G7 struct {
	ID   int64
	Name string
	R0   *G0
	R1   *G1
	R2   *G2
	R3   *G3
	R4   *G4
	R5   *G5
	R6   *G6
	R8   *G8
}

type G8 struct {
	ID   int64
	Name string
	R0   *G0
	R1   *G1
	R2   *G2
	R3   *G3
	R4   *G4
	R5   *G5
	R6   *G6
	R7   *G7
}

type Loop []Loop

func Graph(db *sqlx.DB) {
	var g G0
	_ = db.Get(&g, `SELECT id, email AS name, id AS "r1.r2.id" FROM users`)
	_ = db.Get(&g, `SELECT id, email AS nope FROM users`)  // want "column `nope` has no field in graph\\.G0"
	_ = db.Get(&g, `SELECT id AS "r1.r2.nope" FROM users`) // want "column `r1.r2.nope` has no field in graph\\.G0"
	var loop struct{ ID Loop }
	_ = db.Get(&loop, `SELECT id FROM users`) // want "use int64 or int in Go"
}
