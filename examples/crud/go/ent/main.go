package main

import (
	"database/sql"
	"encoding/json"
	"log"
	"net/http"
	"os"
	"strconv"

	entsql "entgo.io/ent/dialect/sql"
	_ "github.com/jackc/pgx/v5/stdlib"

	"github.com/jirikuncar/sqlty/examples/crud/go/ent/db"
)

type NewUser struct {
	Email string  `json:"email"`
	Name  *string `json:"name"`
}

func main() {
	conn, err := sql.Open("pgx", os.Getenv("DATABASE_URL"))
	if err != nil {
		log.Fatal(err)
	}
	client := db.NewClient(db.Driver(entsql.OpenDB("postgres", conn)))
	http.HandleFunc("GET /users/{id}", func(w http.ResponseWriter, r *http.Request) {
		id, err := strconv.ParseInt(r.PathValue("id"), 10, 64)
		if err != nil {
			http.Error(w, err.Error(), http.StatusBadRequest)
			return
		}
		user, err := client.User.Get(r.Context(), id)
		if db.IsNotFound(err) {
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
		user, err := client.User.Create().SetEmail(body.Email).SetNillableName(body.Name).Save(r.Context())
		reply(w, http.StatusCreated, user, err)
	})
	log.Fatal(http.ListenAndServe("127.0.0.1:"+os.Args[1], nil))
}

func reply(w http.ResponseWriter, status int, user *db.User, err error) {
	if err != nil {
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	}
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	json.NewEncoder(w).Encode(user)
}
