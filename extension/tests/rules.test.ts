// Runs with Node's built-in test runner (`npm test`); no browser needed.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  type SiteRule,
  blockedPath,
  blockedUrl,
  covers,
  originalUrl,
  ruleFor,
  tabPatterns,
  toDnr,
} from "../src/rules.ts";

const BASE = "chrome-extension://jcijflkamabmflejppadihfbikhmecie/";
const youtube: SiteRule = {
  domain: "youtube.com",
  except: ["music.youtube.com"],
  serviceId: 1,
  focus: true,
  hours: false,
};
const deeper: SiteRule = {
  ...youtube,
  domain: "a.music.youtube.com",
  except: ["x.a.music.youtube.com"],
};

test("covers is label-aligned", () => {
  assert.ok(covers("youtube.com", "youtube.com"));
  assert.ok(covers("youtube.com", "m.youtube.com"));
  assert.ok(!covers("youtube.com", "notyoutube.com"));
  assert.ok(!covers("youtube.com", "youtube.com.evil.net"));
});

test("the most specific rule wins, as in the app", () => {
  // Same cases as site_rules.rs.
  const rules = [youtube, deeper];
  const blocked = (h: string) => ruleFor(rules, h) !== undefined;
  assert.ok(blocked("youtube.com"));
  assert.ok(blocked("www.youtube.com"));
  assert.ok(!blocked("music.youtube.com"));
  assert.ok(blocked("a.music.youtube.com"));
  assert.ok(!blocked("x.a.music.youtube.com"));
  assert.ok(!blocked("notyoutube.com"));
});

test("each rule redirects page loads to the blocked page, keeping the address", () => {
  const [r] = toDnr([youtube], BASE);
  assert.equal(r.id, 1);
  assert.equal(r.action.type, "redirect");
  assert.deepEqual(r.condition.requestDomains, ["youtube.com"]);
  assert.deepEqual(r.condition.excludedRequestDomains, ["music.youtube.com"]);
  assert.deepEqual(r.condition.resourceTypes, ["main_frame"]);
  assert.equal(r.condition.regexFilter, "^(https?://.*)$");
  assert.equal(
    r.action.redirect?.regexSubstitution,
    `${BASE}blocked.html?d=youtube.com&f=1&h=0&s=1#\\1`,
  );
});

test("what the substitution produces leads back to the original address", () => {
  const [r] = toDnr([youtube], BASE);
  const asked = "https://www.youtube.com/watch?v=abc&t=10#comments";
  const filter = new RegExp(r.condition.regexFilter!);
  const sent = asked.replace(filter, r.action.redirect!.regexSubstitution!.replace("\\1", "$1"));
  const page = new URL(sent);
  assert.equal(page.pathname, "/blocked.html");
  assert.equal(page.searchParams.get("d"), "youtube.com");
  assert.equal(originalUrl(page.hash), asked);
});

test("only web addresses are taken back", () => {
  assert.equal(originalUrl("#https://example.com/a"), "https://example.com/a");
  assert.equal(originalUrl("#javascript:alert(1)"), null);
  assert.equal(originalUrl(""), null);
});

test("rules without exceptions have no exclusion and ids are unique", () => {
  const other: SiteRule = {
    domain: "news.example.com",
    except: [],
    serviceId: null,
    focus: true,
    hours: false,
  };
  const dnr = toDnr([youtube, other], BASE);
  assert.deepEqual(
    dnr.map((r) => r.id),
    [1, 2],
  );
  assert.equal(dnr[1].condition.excludedRequestDomains, undefined);
  assert.equal(blockedPath(other), "/blocked.html?d=news.example.com&f=1&h=0");
  assert.equal(
    blockedUrl(BASE, other, "https://news.example.com/x"),
    `${BASE}blocked.html?d=news.example.com&f=1&h=0#https://news.example.com/x`,
  );
});

test("tab patterns cover the domain and its subdomains once", () => {
  assert.deepEqual(tabPatterns([youtube, youtube]), ["*://youtube.com/*", "*://*.youtube.com/*"]);
});
