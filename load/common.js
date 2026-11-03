import http from "k6/http";
import { check } from "k6";

export const BASE = __ENV.BASE || "http://localhost:8080";
export const PEOPLE = Number(__ENV.PEOPLE || 10000);
const API = `${BASE}/api/v1`;

/** Signs in a seeded person; most virtual users are ordinary members. */
export function signIn(n) {
  const reply = http.post(
    `${API}/auth/login`,
    JSON.stringify({ email: `seed${n}@example.test`, password: "password", client: "native" }),
    { headers: { "Content-Type": "application/json" }, tags: { name: "login" } },
  );
  check(reply, { "signed in": (r) => r.status === 200 });
  return reply.json("session.token");
}

export function someone() {
  // Skip the first hundred, who have most of the followers.
  return 100 + Math.floor(Math.random() * (PEOPLE - 100));
}

export function get(token, path, name) {
  const reply = http.get(`${API}${path}`, {
    headers: token ? { Authorization: `Bearer ${token}` } : {},
    tags: { name },
  });
  check(reply, { [`${name} ok`]: (r) => r.status === 200 });
  return reply;
}

export function send(token, method, path, body, name) {
  const reply = http.request(method, `${API}${path}`, body ? JSON.stringify(body) : null, {
    headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
    tags: { name },
  });
  check(reply, { [`${name} ok`]: (r) => r.status >= 200 && r.status < 300 });
  return reply;
}
