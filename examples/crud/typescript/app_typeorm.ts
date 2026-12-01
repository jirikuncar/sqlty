import Fastify from "fastify";
import { DataSource, EntitySchema } from "typeorm";

type User = { id: number; email: string; name: string | null; created_at: Date };

const Users = new EntitySchema<User>({
  name: "users",
  columns: {
    id: { type: "bigint", primary: true, generated: true },
    email: { type: "text", unique: true },
    name: { type: "text", nullable: true },
    created_at: { type: "timestamptz", createDate: true },
  },
});

const db = await new DataSource({
  type: "postgres",
  url: process.env.DATABASE_URL,
  entities: [Users],
  poolSize: 1,
}).initialize();
const users = db.getRepository(Users);
const app = Fastify();

app.get<{ Params: { id: string } }>("/users/:id", async (req, reply) => {
  const user = await users.findOneBy({ id: Number(req.params.id) });
  return user ?? reply.code(404).send();
});

app.post<{ Body: { email: string; name?: string | null } }>("/users", async (req, reply) => {
  const { email, name = null } = req.body;
  return reply.code(201).send(await users.save({ email, name }));
});

await app.listen({ host: "127.0.0.1", port: Number(process.argv[2]) });
