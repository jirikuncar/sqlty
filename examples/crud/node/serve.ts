import { createServer } from "node:http";

export const DSN = process.env.DATABASE_URL ?? "postgresql://postgres@127.0.0.1:54331/crud";

type Handlers = {
  getUser: (id: string) => Promise<object | undefined>;
  addUser: (email: string, name: string | null) => Promise<object>;
};

const json = (_key: string, value: unknown) => (typeof value === "bigint" ? value.toString() : value);

export function serve({ getUser, addUser }: Handlers) {
  createServer(async (req, res) => {
    let status = 200;
    let body: object | undefined;
    if (req.method === "POST") {
      const chunks: Buffer[] = [];
      for await (const chunk of req) chunks.push(chunk);
      const { email, name = null } = JSON.parse(Buffer.concat(chunks).toString());
      status = 201;
      body = await addUser(email, name);
    } else {
      body = await getUser(req.url!.slice("/users/".length));
      status = body ? 200 : 404;
    }
    const data = JSON.stringify(body ?? null, json);
    res.writeHead(status, { "Content-Type": "application/json", "Content-Length": Buffer.byteLength(data) });
    res.end(data);
  }).listen(Number(process.argv[2]), "127.0.0.1");
}
