// Posting: authors post at a steady rate, and each then reads their own
// home feed until the new post is on it. With `database.read_url` set
// that read goes to the replica, so what is measured is a member seeing
// their own post: the fan-out job's wait in the queue, its first
// transaction (the author's own inbox row) and the replica's replay, from
// the answer to POST /feed-posts to the first home page that shows it.
// How long the author's followers wait is the worker's
// `una_timeline_fan_out_lag_seconds`, which load/run.sh prints.
import { sleep } from "k6";
import exec from "k6/execution";
import { Counter, Trend } from "k6/metrics";
import { get, send, signIn, someone } from "./common.js";

const RATE = Number(__ENV.RATE || 10); // posts a second, over all authors
const AUTHORS = Number(__ENV.AUTHORS || 50);
const WAIT_MS = Number(__ENV.WAIT_MS || 10000); // then a post counts as missing

const inHome = new Trend("own_post_in_home", true);
const missing = new Counter("own_post_missing");
const followers = new Trend("author_followers");

export const options = {
  scenarios: {
    posting: {
      executor: "constant-arrival-rate",
      rate: RATE,
      timeUnit: "1s",
      duration: __ENV.DURATION || "2m",
      preAllocatedVUs: AUTHORS,
      maxVUs: AUTHORS,
    },
  },
  thresholds: {
    "http_req_duration{name:post}": ["p(99)<100"],
    "http_req_duration{name:own_home}": ["p(99)<50"],
    own_post_missing: ["count==0"],
    checks: ["rate>0.99"],
  },
};

export function setup() {
  return {
    authors: Array.from({ length: AUTHORS }, () => {
      const token = signIn(someone());
      const profile = get(token, "/me", "me").json("active_profile_id");
      const connections = get(token, `/profiles/${profile}/connections`, "connections");
      return { token, followers: connections.json("followers") };
    }),
  };
}

export default function (data) {
  // Each post is the next author's, so that no one reaches the 60 feed
  // posts an hour members may write however the executor spreads them.
  const author = data.authors[exec.scenario.iterationInTest % data.authors.length];
  const posted = send(author.token, "POST", "/feed-posts", { body_html: `<p>Posted at ${Date.now()}</p>` }, "post");
  if (posted.status !== 201) return;
  followers.add(author.followers);
  const activity = posted.json("id");
  const answered = Date.now();
  while (Date.now() - answered < WAIT_MS) {
    const items = get(author.token, "/feeds/home?limit=5", "own_home").json("items") || [];
    if (items.some((a) => a.id === activity)) {
      inHome.add(Date.now() - answered);
      return;
    }
    sleep(0.02);
  }
  missing.add(1);
}
