import { Kysely, PostgresDialect, type Generated } from "kysely";
import pg from "pg";
import { DSN, serve } from "./serve.ts";

interface Database {
  users: {
    id: Generated<string>;
    email: string;
    name: string | null;
    created_at: Generated<Date>;
  };
}

const db = new Kysely<Database>({
  dialect: new PostgresDialect({ pool: new pg.Pool({ connectionString: DSN, max: 1 }) }),
});

serve({
  getUser: (id) => db.selectFrom("users").selectAll().where("id", "=", id).executeTakeFirst(),
  addUser: (email, name) =>
    db.insertInto("users").values({ email, name }).returningAll().executeTakeFirstOrThrow(),
});
