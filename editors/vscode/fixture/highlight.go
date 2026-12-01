package main

func main() {
	raw := `--sql
	SELECT name FROM users WHERE id = $1`
	quoted := "--sql\nSELECT \"name\" FROM users"
	plain := "SELECT plain FROM users"
}
