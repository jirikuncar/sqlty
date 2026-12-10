package clean

import (
	"context"
	"database/sql"
	"database/sql/driver"
	"net"
	"net/netip"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgtype"

	"github.com/jirikuncar/sqlty/go"
	"github.com/jirikuncar/sqlty/go/pgxq"
)

type User struct {
	ID        int64
	Email     string
	Name      *string
	CreatedAt time.Time `db:"created_at"`
}

var GetUser = sqlty.SQL[User, func(email string)](`
	SELECT id, email, name, created_at FROM users WHERE email = $1`)

type UserPosts struct {
	Email string
	Title *string
	Posts int64
}

var ListUserPosts = sqlty.SQL[UserPosts, sqlty.NoParams](`
	SELECT u.email, p.title, COUNT(*) OVER (PARTITION BY u.id) AS posts
	FROM users u LEFT JOIN posts p ON p.user_id = u.id`)

var AddUser = sqlty.SQL[sqlty.NoRows, func(email string, name *string)](`
	INSERT INTO users (email, name) VALUES ($1, $2)`)

type UserID int64

type Base struct {
	ID UserID
}

// Scanned holds what pgx scans each column into besides the plain types.
type Scanned struct {
	Base
	Name      sql.NullString
	CreatedAt sql.NullTime `db:"created_at"`
	Email     any
}

var GetScanned = sqlty.SQL[Scanned, func(id any)](`
	SELECT id, name, created_at, email FROM users WHERE id = $1`)

var GetByID = sqlty.SQL[Base, func(id int64)]("SELECT id FROM users WHERE id = $1")

const someID = 7

type UUID [16]byte

// Kinds holds a Go type for each SQL type pgx scans.
type Kinds struct {
	Small   int16
	Regular int32
	Flag    bool
	Ratio   float64
	Approx  float32
	Price   pgtype.Numeric
	Born    time.Time
	Token   UUID
	Raw     []byte
	Code    string `db:"CODE"`
	Tags    []string
	Doc     map[string]any
	note    string
	Skipped string `db:"-"`
}

var ListKinds = sqlty.SQL[Kinds, sqlty.NoParams](`
	SELECT small, regular, flag, ratio, approx, price, born, token, raw, code, tags, doc FROM kinds`)

// Bytes holds text and binary columns as byte slices.
type Bytes struct {
	Raw  []uint8
	Code []byte
}

var GetBytes = sqlty.SQL[Bytes, sqlty.NoParams]("SELECT raw, code FROM kinds")

var Count = sqlty.SQL[int64, sqlty.NoParams]("SELECT count(*) FROM users")

var Spent = sqlty.SQL[pgtype.Numeric, func(userID int64)]("SELECT sum(price) FROM kinds WHERE regular = $1")

var Newest = sqlty.SQL[time.Time, sqlty.NoParams]("SELECT created_at FROM users LIMIT 1")

var Flagged = sqlty.SQL[sqlty.NoRows, func(flag bool, ratio float64, code string, approx complex128)](
	"UPDATE kinds SET flag = $1, ratio = $2, code = $3 WHERE doc = $4")

type Mood string

// Money scans and encodes itself.
type Money struct{ cents int64 }

func (m *Money) Scan(src any) error { return nil }

func (m Money) Value() (driver.Value, error) { return m.cents, nil }

// Extras holds the PostgreSQL types beyond numbers, text and time.
type Extras struct {
	Feeling Mood
	Span    time.Duration
	Addr    netip.Prefix
	Mac     net.HardwareAddr
	Ref     uint32
	Cost    Money
}

var ListExtras = sqlty.SQL[Extras, sqlty.NoParams]("SELECT feeling, span, addr, mac, ref, cost FROM extras")

var SetCost = sqlty.SQL[sqlty.NoRows, func(cost Money, feeling string)]("UPDATE extras SET cost = $1 WHERE feeling = $2")

var TotalCost = sqlty.SQL[Money, sqlty.NoParams]("SELECT cost FROM extras LIMIT 1")

var AnyName = sqlty.SQL[sql.NullString, sqlty.NoParams]("SELECT name FROM users LIMIT 1")

func Use(ctx context.Context, conn *pgx.Conn) {
	_, _ = pgxq.One(ctx, conn, GetUser, "ada@example.com")
	_, _ = pgxq.All(ctx, conn, ListUserPosts)
	_, _ = pgxq.Exec(ctx, conn, AddUser, "ada@example.com", nil)
	_, _ = pgxq.One(ctx, conn, GetScanned, 1)
	_, _ = pgxq.One(ctx, conn, GetByID, 42)
	_, _ = pgxq.One(ctx, conn, GetByID, -(someID + 1))
	_, _ = pgxq.One(ctx, conn, GetByID, int64(5))
	_, _ = pgxq.One[Base, func(id int64)](ctx, conn, GetByID, 1)
	_, _ = pgxq.Exec[sqlty.NoParams](ctx, conn, sqlty.SQL[sqlty.NoRows, sqlty.NoParams]("DELETE FROM posts WHERE true"))
	_, _ = pgxq.Exec(ctx, conn, Flagged, true, 1.5, "x", 2i)
	func() {}()
	var id int
	_, _ = pgxq.One(ctx, conn, GetByID, id)
	_, _ = pgxq.One(ctx, conn, GetByID, min(1, 2))
	_, _ = pgxq.All(ctx, conn, Count)
	_, _ = conn.Query(ctx, string(GetByID), 1)
	_ = conn.QueryRow(ctx, string(GetByID), int64(1))
	_, _ = conn.Query(ctx, string(GetByID), pgx.QueryExecModeSimpleProtocol, 1)
	_, _ = pgxq.Exec(ctx, conn, SetCost, Money{}, "ok")
	for _, err := range pgxq.Each(ctx, conn, GetByID, 1) {
		_ = err
	}
	var b pgx.Batch
	var bases []Base
	var base Base
	b.Queue(string(GetByID), 1)
	pgxq.QueueAll(&b, &bases, GetByID, 1)
	pgxq.QueueOne(&b, &base, GetByID, 1)
	pgxq.QueueExec(&b, SetCost, Money{}, "ok")
	_, _ = conn.Prepare(ctx, "by_id", string(GetByID))
}

type Address struct {
	Street *string
	Zip    *int32
	note   string
}

type Person struct {
	Name *string
	Home *Address
}

type Contact struct {
	ID   int64
	Home Address
	Work *Address
	Past []*Address
	Who  Person
}

var GetContact = sqlty.SQL[Contact, sqlty.NoParams]("SELECT id, home, work, past, who FROM contacts")

type Tag struct {
	Name string
	Note *string
}

type Tagged struct {
	Tag Tag
}

var GetTag = sqlty.SQL[Tagged, sqlty.NoParams]("SELECT tag FROM tagged")

type L3 struct{ N *string }

type L2 struct{ Z *L3 }

type L1 struct{ Y *[]L2 }

type Deep struct{ D []L1 }

var GetDeep = sqlty.SQL[Deep, sqlty.NoParams]("SELECT d FROM deep")

var HomeText = sqlty.SQL[string, sqlty.NoParams]("SELECT home FROM contacts")

var PastText = sqlty.SQL[[]string, sqlty.NoParams]("SELECT past FROM contacts")

var PastRaw = sqlty.SQL[[]byte, sqlty.NoParams]("SELECT past FROM contacts")

// Generic takes its row and parameter types from the caller.
func Generic[R, P any]() sqlty.SQL[R, P] {
	return "SELECT id, email FROM users WHERE id = $1"
}
