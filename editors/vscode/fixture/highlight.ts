const id = 1;
const tagged = sql`--sql
  SELECT name FROM users WHERE id = ${id} AND ${{ id }.id} = 1
`;
const escaped = `--sql\nSELECT \`name\` FROM users`;
const plain = `SELECT plain FROM users`;
