import { eq } from "drizzle-orm";
import { drizzle } from "drizzle-orm/node-postgres";
import { bigint, pgTable, text, timestamp } from "drizzle-orm/pg-core";
import Fastify from "fastify";

const users = pgTable("users", {
  id: bigint({ mode: "number" }).primaryKey().generatedAlwaysAsIdentity(),
  email: text().notNull().unique(),
  name: text(),
  created_at: timestamp({ withTimezone: true }).notNull().defaultNow(),
});

const db = drizzle({ connection: { connectionString: process.env.DATABASE_URL!, max: 1 } });
const app = Fastify();

app.get<{ Params: { id: string } }>("/users/:id", async (req, reply) => {
  const [user] = await db.select().from(users).where(eq(users.id, Number(req.params.id)));
  return user ?? reply.code(404).send();
});

app.post<{ Body: { email: string; name?: string | null } }>("/users", async (req, reply) => {
  const { email, name = null } = req.body;
  const [user] = await db.insert(users).values({ email, name }).returning();
  return reply.code(201).send(user);
});

await app.listen({ host: "127.0.0.1", port: Number(process.argv[2]) });
