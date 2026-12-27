// An Audiobookshelf stand-in for the e2e tests (package F, #36): the answers are shaped like
// the public API documentation (`GET /api/me` with `mediaProgress`, `GET /api/libraries`,
// `GET /api/items/<id>`); nothing of the GPL server is used. Every key that starts with
// `abs-` is accepted and has its own progress list, so specs that share the instance do not
// see each other's books; `POST /__e2e/progress` with `{"key", "progress": [...]}` sets it.
import { createServer } from "node:http";

const port = Number(process.env.ABS_MOCK_PORT ?? 3017);
const lists = new Map(); // key -> media progress list

const books = {
  li_e2e_1: { title: "Quiet Harbour", author: "Robin Reed", year: "2014", asin: "B00E2E0001" },
  li_e2e_2: { title: "Night Ferry", author: "Kim Vale", year: "2019", asin: null },
};

function item(id) {
  const b = books[id];
  return {
    id,
    mediaType: "book",
    media: {
      metadata: { title: b.title, authorName: b.author, publishedYear: b.year, isbn: null, asin: b.asin },
      duration: 36000,
      audioFiles: [{ ino: "1" }],
    },
  };
}

function json(res, status, body) {
  res.writeHead(status, { "content-type": "application/json" });
  res.end(JSON.stringify(body));
}

createServer((req, res) => {
  const url = new URL(req.url, `http://127.0.0.1:${port}`);
  if (url.pathname === "/health") {
    return json(res, 200, { ok: true });
  }
  if (req.method === "POST" && url.pathname === "/__e2e/progress") {
    let body = "";
    req.on("data", (c) => (body += c));
    req.on("end", () => {
      const { key, progress } = JSON.parse(body);
      lists.set(key, progress);
      json(res, 204, {});
    });
    return;
  }
  const key = (req.headers.authorization ?? "").replace(/^Bearer /, "");
  if (!key.startsWith("abs-")) {
    return json(res, 401, { error: "Unauthorized" });
  }
  if (url.pathname === "/api/me") {
    return json(res, 200, { id: "u1", username: "robin", type: "user", mediaProgress: lists.get(key) ?? [] });
  }
  if (url.pathname === "/api/libraries") {
    return json(res, 200, { libraries: [{ id: "lib1", name: "Audiobooks", mediaType: "book" }] });
  }
  const m = url.pathname.match(/^\/api\/items\/([\w-]+)$/);
  if (m && books[m[1]]) {
    return json(res, 200, item(m[1]));
  }
  json(res, 404, { error: "Not found" });
}).listen(port, "127.0.0.1", () => console.log(`audiobookshelf mock on ${port}`));
