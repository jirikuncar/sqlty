import postgres from "postgres";
import { DSN, serve } from "./serve.ts";

const sql = postgres(DSN, { max: 1 });

serve({
  async getUser(id) {
    const [user] = await sql<{ id: string; email: string; name: string | null; created_at: Date }[]>`SELECT id, email, name, created_at FROM users WHERE id = ${id}`;
    return user;
  },
  async addUser(email, name) {
    const [user] = await sql<{ id: string; email: string; name: string | null; created_at: Date }[]>`
      INSERT INTO users (email, name) VALUES (${email}, ${name})
      RETURNING id, email, name, created_at`;
    return user;
  },
});
