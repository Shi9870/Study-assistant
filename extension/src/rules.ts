// Turns the app's site rules into Chrome declarativeNetRequest rules.
// All decisions are made by the app; this only translates them. Pure, so it
// is tested with Node (`npm test`) without a browser.

/** One blocked domain, as the app sends it (see site_rules.rs). */
export type SiteRule = {
  /** Blocked, with all its subdomains. */
  domain: string;
  /** Subdomains of `domain` that stay open. */
  except: string[];
  serviceId: number | null;
  focus: boolean;
  hours: boolean;
};

type DnrRule = chrome.declarativeNetRequest.Rule;

/** True if `host` is `domain` or one of its subdomains. */
export function covers(domain: string, host: string): boolean {
  return host === domain || host.endsWith(`.${domain}`);
}

/** The extension page a blocked site is sent to, with why. */
export function blockedPath(r: SiteRule): string {
  const q = new URLSearchParams({
    d: r.domain,
    f: r.focus ? "1" : "0",
    h: r.hours ? "1" : "0",
  });
  if (r.serviceId !== null) q.set("s", String(r.serviceId));
  return `/blocked.html?${q}`;
}

/**
 * The blocked page for `r`, carrying the address that was asked for after
 * `#`, so the page can go back there once the site may be opened. The
 * address stays in the tab; it is never sent to the app.
 */
export function blockedUrl(base: string, r: SiteRule, original: string): string {
  return `${base.replace(/\/$/, "")}${blockedPath(r)}#${original}`;
}

/**
 * One redirect per blocked domain. Only page loads (main frames) are
 * redirected, so a video embedded in another site keeps working. `base` is
 * the extension's own origin (`chrome.runtime.getURL("")`).
 */
export function toDnr(rules: SiteRule[], base: string): DnrRule[] {
  return rules.map((r, i) => {
    const condition: chrome.declarativeNetRequest.RuleCondition = {
      requestDomains: [r.domain],
      // Captures the whole address for the substitution below.
      regexFilter: "^(https?://.*)$",
      resourceTypes: ["main_frame" as chrome.declarativeNetRequest.ResourceType],
    };
    if (r.except.length) condition.excludedRequestDomains = [...r.except];
    return {
      id: i + 1,
      priority: 1,
      action: {
        type: "redirect" as chrome.declarativeNetRequest.RuleActionType,
        redirect: { regexSubstitution: blockedUrl(base, r, "\\1") },
      },
      condition,
    };
  });
}

/** The address a blocked page was asked for, from its own address. */
export function originalUrl(hash: string): string | null {
  const url = hash.replace(/^#/, "");
  return /^https?:\/\//.test(url) ? url : null;
}

/** The rule that blocks `host`, if any (what Chrome does with `toDnr`). */
export function ruleFor(rules: SiteRule[], host: string): SiteRule | undefined {
  return rules.find((r) => covers(r.domain, host) && !r.except.some((e) => covers(e, host)));
}

/** URL patterns for finding open tabs that may need to be sent away. */
export function tabPatterns(rules: SiteRule[]): string[] {
  return [...new Set(rules.flatMap((r) => [`*://${r.domain}/*`, `*://*.${r.domain}/*`]))];
}
