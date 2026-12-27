// A Jellyfin stand-in for the e2e tests (#42): answers shaped like the OpenAPI document of
// api.jellyfin.org (`GET /Users`, `GET /Items` with `userId`, `filters=IsPlayed`, `ids`);
// nothing of the GPL server is used. The API key `jf-e2e` is accepted, as
// `Authorization: MediaBrowser Token="jf-e2e"`.
import { createServer } from "node:http";

const port = Number(process.env.JELLYFIN_MOCK_PORT ?? 3018);

const played = [
  {
    Id: "m1", Name: "Heat", Type: "Movie", ProductionYear: 1995, ProviderIds: { Tmdb: "949" },
    UserData: { Played: true, PlayCount: 1, LastPlayedDate: "2025-12-01T20:00:00.0000000Z" },
  },
  {
    Id: "m2", Name: "A home video", Type: "Movie", ProviderIds: {},
    UserData: { Played: true, LastPlayedDate: "2025-12-02T20:00:00Z" },
  },
];

function json(res, status, body) {
  res.writeHead(status, { "content-type": "application/json" });
  res.end(JSON.stringify(body));
}

createServer((req, res) => {
  const url = new URL(req.url, `http://127.0.0.1:${port}`);
  if (url.pathname === "/health") {
    return json(res, 200, { ok: true });
  }
  if (req.headers.authorization !== 'MediaBrowser Token="jf-e2e"') {
    return json(res, 401, {});
  }
  if (url.pathname === "/Users") {
    return json(res, 200, [{ Name: "admin", Id: "u0" }, { Name: "robin", Id: "u1" }]);
  }
  if (url.pathname === "/Items" && url.searchParams.get("filters") === "IsPlayed") {
    const start = Number(url.searchParams.get("startIndex") ?? 0);
    const limit = Number(url.searchParams.get("limit") ?? 100);
    return json(res, 200, { TotalRecordCount: played.length, StartIndex: start, Items: played.slice(start, start + limit) });
  }
  if (url.pathname === "/Items") {
    return json(res, 200, { Items: [] });
  }
  json(res, 404, {});
}).listen(port, "127.0.0.1", () => console.log(`jellyfin mock on ${port}`));
