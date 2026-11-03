// Reading: what most traffic is. Each virtual user signs in once and
// scrolls a feed a few pages deep, then opens a profile timeline.
import { sleep } from "k6";
import { get, signIn, someone } from "./common.js";

export const options = {
  scenarios: {
    members: { executor: "constant-vus", vus: 50, duration: "2m" },
    guests: { executor: "constant-vus", vus: 20, duration: "2m", exec: "guest" },
  },
  thresholds: {
    "http_req_duration{name:home}": ["p(99)<50"],
    "http_req_duration{name:public}": ["p(99)<50"],
    "http_req_duration{name:hot}": ["p(99)<50"],
    "http_req_duration{name:for_you}": ["p(99)<50"],
    "http_req_duration{name:timeline}": ["p(99)<50"],
    "http_req_duration{name:post}": ["p(99)<15"],
    checks: ["rate>0.99"],
  },
};

export function setup() {
  return { tokens: Array.from({ length: 50 }, () => signIn(someone())) };
}

function scroll(token, path, name) {
  let cursor = null;
  for (let page = 0; page < 3; page++) {
    const query = cursor ? `${path}?cursor=${encodeURIComponent(cursor)}` : path;
    const reply = get(token, query, name);
    cursor = reply.json("next_cursor");
    if (!cursor) break;
    sleep(0.2);
  }
}

export default function (data) {
  const token = data.tokens[__VU % data.tokens.length];
  scroll(token, "/feeds/home", "home");
  scroll(token, "/feeds/for-you", "for_you");
  const page = get(token, "/feeds/home", "home");
  const items = page.json("items") || [];
  if (items.length) {
    const item = items[Math.floor(Math.random() * items.length)];
    get(token, `/feed-posts/${item.object.id}`, "post");
    if (item.actor) scroll(token, `/profiles/${item.actor.id}/timeline`, "timeline");
  }
  sleep(1);
}

export function guest() {
  scroll(null, "/feeds/public", "public");
  scroll(null, "/feeds/hot", "hot");
  sleep(1);
}
