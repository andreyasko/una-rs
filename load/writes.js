// Writing: posting, reacting and commenting, which fan out and notify.
import { sleep } from "k6";
import exec from "k6/execution";
import { get, send, signIn, someone } from "./common.js";

// Members may write 60 feed posts an hour: each iteration is the next of
// this many people, so that what is measured is posting, not that quota.
const PEOPLE_WRITING = Number(__ENV.WRITERS || 100);

export const options = {
  vus: 20,
  duration: "2m",
  thresholds: {
    "http_req_duration{name:post}": ["p(99)<100"],
    "http_req_duration{name:react}": ["p(99)<50"],
    "http_req_duration{name:comment}": ["p(99)<100"],
    checks: ["rate>0.99"],
  },
};

export function setup() {
  return { tokens: Array.from({ length: PEOPLE_WRITING }, () => signIn(someone())) };
}

export default function (data) {
  const token = data.tokens[exec.scenario.iterationInTest % data.tokens.length];
  send(token, "POST", "/feed-posts", { body_html: `<p>Load test at ${Date.now()}</p>` }, "post");
  const items = get(token, "/feeds/public", "public").json("items") || [];
  for (const item of items.slice(0, 3)) {
    send(token, "PUT", `/content/${item.object.id}/reaction`, { kind: "like" }, "react");
  }
  if (items.length) {
    send(token, "POST", `/content/${items[0].object.id}/comments`, { body: "Nice one." }, "comment");
  }
  sleep(1);
}
