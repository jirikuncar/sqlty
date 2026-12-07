ALTER TABLE users ENABLE ROW LEVEL SECURITY;
CREATE POLICY t ON users USING (id = current_setting('app.user')::int);
