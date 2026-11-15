import http from "k6/http";
import { check } from "k6";

// One server, or several separated by commas: each virtual user keeps to
// one of them, as a client behind a balancer that pins it would.
export const BASES = (__ENV.BASE || "http://localhost:8080").split(",");
export const PEOPLE = Number(__ENV.PEOPLE || 10000);

/** The API of the server this virtual user talks to; setup() uses the first. */
export function api() {
  return `${BASES[__VU % BASES.length]}/api/v1`;
}

/**
 * Signs in a seeded person; most virtual users are ordinary members. Each
 * signs in from an address of their own (the servers must trust one proxy
 * hop, as load/run.sh starts them): from one address, sign-ins stop at 30
 * in ten minutes, and a scenario measures that limit.
 */
export function signIn(n) {
  const address = `10.${(n >> 16) & 255}.${(n >> 8) & 255}.${n & 255}`;
  const reply = http.post(
    `${api()}/auth/login`,
    JSON.stringify({ email: `seed${n}@example.test`, password: "password", client: "native" }),
    {
      headers: { "Content-Type": "application/json", "X-Forwarded-For": address },
      tags: { name: "login" },
    },
  );
  check(reply, { "signed in": (r) => r.status === 200 });
  return reply.json("session.token");
}

export function someone() {
  // Skip the first hundred, who have most of the followers.
  return 100 + Math.floor(Math.random() * (PEOPLE - 100));
}

export function get(token, path, name) {
  const reply = http.get(`${api()}${path}`, {
    headers: token ? { Authorization: `Bearer ${token}` } : {},
    tags: { name },
  });
  check(reply, { [`${name} ok`]: (r) => r.status === 200 });
  return reply;
}

export function send(token, method, path, body, name) {
  const reply = http.request(method, `${api()}${path}`, body ? JSON.stringify(body) : null, {
    headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
    tags: { name },
  });
  check(reply, { [`${name} ok`]: (r) => r.status >= 200 && r.status < 300 });
  return reply;
}
