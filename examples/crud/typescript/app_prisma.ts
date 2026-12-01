import { PrismaPg } from "@prisma/adapter-pg";
import Fastify from "fastify";
import { PrismaClient } from "./generated/prisma/client.ts";

const prisma = new PrismaClient({
  adapter: new PrismaPg({ connectionString: process.env.DATABASE_URL!, max: 1 }),
});
const app = Fastify();

app.get<{ Params: { id: string } }>("/users/:id", async (req, reply) => {
  const user = await prisma.user.findUnique({ where: { id: Number(req.params.id) } });
  return user ?? reply.code(404).send();
});

app.post<{ Body: { email: string; name?: string | null } }>("/users", async (req, reply) => {
  const { email, name = null } = req.body;
  return reply.code(201).send(await prisma.user.create({ data: { email, name } }));
});

await app.listen({ host: "127.0.0.1", port: Number(process.argv[2]) });
