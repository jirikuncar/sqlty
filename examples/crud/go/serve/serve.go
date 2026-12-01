package serve

import (
	"context"
	"encoding/json"
	"log"
	"net/http"
	"os"
	"strconv"
)

func DSN() string {
	if dsn := os.Getenv("DATABASE_URL"); dsn != "" {
		return dsn
	}
	return "postgresql://postgres@127.0.0.1:54331/crud"
}

type NewUser struct {
	Email string  `json:"email"`
	Name  *string `json:"name"`
}

func Serve[U any](getUser func(context.Context, int64) (*U, error), addUser func(context.Context, NewUser) (*U, error)) {
	mux := http.NewServeMux()
	mux.HandleFunc("GET /users/{id}", func(w http.ResponseWriter, r *http.Request) {
		id, err := strconv.ParseInt(r.PathValue("id"), 10, 64)
		if err != nil {
			http.Error(w, err.Error(), http.StatusBadRequest)
			return
		}
		user, err := getUser(r.Context(), id)
		reply(w, http.StatusOK, user, err)
	})
	mux.HandleFunc("POST /users", func(w http.ResponseWriter, r *http.Request) {
		var body NewUser
		if err := json.NewDecoder(r.Body).Decode(&body); err != nil {
			http.Error(w, err.Error(), http.StatusBadRequest)
			return
		}
		user, err := addUser(r.Context(), body)
		reply(w, http.StatusCreated, user, err)
	})
	log.Fatal(http.ListenAndServe("127.0.0.1:"+os.Args[1], mux))
}

func reply[U any](w http.ResponseWriter, status int, user *U, err error) {
	switch {
	case err != nil:
		http.Error(w, err.Error(), http.StatusInternalServerError)
		return
	case user == nil:
		status = http.StatusNotFound
	}
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	json.NewEncoder(w).Encode(user)
}
