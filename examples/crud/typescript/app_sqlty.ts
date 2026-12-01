import Fastify from "fastify";
import postgres from "postgres";

const sql = postgres(process.env.DATABASE_URL!, { max: 1 });
const app = Fastify();

app.get<{ Params: { id: string } }>("/users/:id", async (req, reply) => {
  const [user] = await sql<{ id: string; email: string; name: string | null; created_at: Date }[]>`SELECT id, email, name, created_at FROM users WHERE id = ${req.params.id}`;
  return user ?? reply.code(404).send();
});

app.post<{ Body: { email: string; name?: string | null } }>("/users", async (req, reply) => {
  const { email, name = null } = req.body;
  const [user] = await sql<{ id: string; email: string; name: string | null; created_at: Date }[]>`
    INSERT INTO users (email, name) VALUES (${email}, ${name})
    RETURNING id, email, name, created_at`;
  return reply.code(201).send(user);
});

await app.listen({ host: "127.0.0.1", port: Number(process.argv[2]) });
