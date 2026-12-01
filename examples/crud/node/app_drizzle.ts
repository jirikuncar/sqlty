import { eq } from "drizzle-orm";
import { drizzle } from "drizzle-orm/node-postgres";
import { bigint, pgTable, text, timestamp } from "drizzle-orm/pg-core";
import { DSN, serve } from "./serve.ts";

const users = pgTable("users", {
  id: bigint({ mode: "bigint" }).primaryKey().generatedAlwaysAsIdentity(),
  email: text().notNull().unique(),
  name: text(),
  created_at: timestamp({ withTimezone: true }).notNull().defaultNow(),
});

const db = drizzle({ connection: { connectionString: DSN, max: 1 } });

serve({
  getUser: async (id) => (await db.select().from(users).where(eq(users.id, BigInt(id))))[0],
  addUser: async (email, name) => (await db.insert(users).values({ email, name }).returning())[0],
});
