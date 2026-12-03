const id = 1;
export const rows = sql`SELECT u. FROM users u WHERE u.id = ${id}`;
