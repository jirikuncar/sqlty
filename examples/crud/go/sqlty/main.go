package main

import (
	"context"
	"encoding/json"
	"errors"
	"log"
	"net/http"
	"os"
	"strconv"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"
	"github.com/jirikuncar/sqlty/go"
	"github.com/jirikuncar/sqlty/go/pgxq"
)

type User struct {
	ID        int64     `json:"id"`
	Email     string    `json:"email"`
	Name      *string   `json:"name"`
	CreatedAt time.Time `json:"created_at" db:"created_at"`
}

type NewUser struct {
	Email string  `json:"email"`
	Name  *string `json:"name"`
}

var GetUser = sqlty.SQL[User, func(id int64)](`
	SELECT id, email, name, created_at FROM users WHERE id = $1`)

var AddUser = sqlty.SQL[User, func(email string, name *string)](`
	INSERT INTO users (email, name) VALUES ($1, $2) RETURNING id, email, name, created_at`)

func main() {
	db, err := pgxpool.New(context.Background(), os.Getenv("DATABASE_URL"))
	if err != nil {
		log.Fatal(err)
	}
	http.HandleFunc("GET /users/{id}", func(w http.ResponseWriter, r *http.Request) {
		id, err := strconv.ParseInt(r.PathValue("id"), 10, 64)
		if err != nil {
			http.Error(w, err.Error(), http.StatusBadRequest)
			return
		}
		user, err := pgxq.One(r.Context(), db, GetUser, id)
		if errors.Is(err, pgx.ErrNoRows) {
			http.NotFound(w, r)
			return
		}
		reply(w, http.StatusOK, user, err)
	})
	http.HandleFunc("POST /users", func(w http.ResponseWriter, r *http.Request) {
		var body NewUser
		if err := json.NewDecoder(r.Body).Decode(&body); err != nil {
			http.Error(w, err.Error(), http.StatusBadRequest)
			return
		}
		user, err := pgxq.One(r.Context(), db, AddUser, body.Email, body.Name)
		reply(w, http.StatusCreated, user, err)
	})
	log.Fatal(http.ListenAndServe("127.0.0.1:"+os.Args[1], nil))
}

func reply(w http.ResponseWriter, status int, user User, err error) {
	if err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	json.NewEncoder(w).Encode(user)
}
