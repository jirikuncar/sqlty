import { DataSource, EntitySchema } from "typeorm";
import { DSN, serve } from "./serve.ts";

type User = { id: string; email: string; name: string | null; created_at: Date };

const Users = new EntitySchema<User>({
  name: "users",
  columns: {
    id: { type: "bigint", primary: true, generated: true },
    email: { type: "text", unique: true },
    name: { type: "text", nullable: true },
    created_at: { type: "timestamptz", createDate: true },
  },
});

const db = await new DataSource({ type: "postgres", url: DSN, entities: [Users], poolSize: 1 }).initialize();
const users = db.getRepository(Users);

serve({
  getUser: async (id) => (await users.findOneBy({ id })) ?? undefined,
  addUser: (email, name) => users.save({ email, name }),
});
