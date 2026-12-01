import { PrismaPg } from "@prisma/adapter-pg";
import { PrismaClient } from "./generated/prisma/client.ts";
import { DSN, serve } from "./serve.ts";

const prisma = new PrismaClient({ adapter: new PrismaPg({ connectionString: DSN, max: 1 }) });

serve({
  getUser: async (id) => (await prisma.user.findUnique({ where: { id: BigInt(id) } })) ?? undefined,
  addUser: (email, name) => prisma.user.create({ data: { email, name } }),
});
