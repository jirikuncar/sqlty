fn main() {
    let quoted = "--sql\nSELECT \"name\" FROM users WHERE id = $1";
    let raw = r"--sql
        SELECT name FROM users";
    let hashed = r#"--sql
        SELECT "name" FROM users"#;
    let plain = "SELECT plain FROM users";
    let bytes = b"--sql\nSELECT bytes FROM users";
}
