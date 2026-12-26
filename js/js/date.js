// Copyright (c) 2026 the Sarita project authors
// `Date` in virtual time and in UTC whatever the host's zone (guide 14.4); ported from Swift's ScriptSDK.dateBootstrap.
const RealDate = Date, P = RealDate.prototype, hostOffset = P.getTimezoneOffset;   // kept: replaced below
const isoDateTime = /^([+-]\d{6}|\d{4})-\d{2}-\d{2}[T ]\d{2}:\d{2}(:\d{2}(\.\d+)?)?$/;
const isoDate = /^([+-]\d{6}|\d{4})(-\d{2}(-\d{2})?)?$/;
const zoned = /GMT|UTC|\b(UT|[ECMP][SD]T)\b|\dZ\b|\d:\d{2}(:\d{2}(\.\d+)?)?\s*[A-Z]*\s*[+-]\d{2}:?\d{2}/i;
const parse = (text) => {
  const s = String(text).trim();
  if (isoDateTime.test(s)) return RealDate.parse(s.replace(" ", "T") + "Z");
  const t = RealDate.parse(s);
  if (Number.isNaN(t) || isoDate.test(s) || zoned.test(s)) return t;
  // Without a zone: read as UTC by naming the zone, so the host's zone (and its daylight-saving changes) never
  // enters. Only a form QuickJS cannot read with a zone appended falls back to undoing the host's offset.
  const utc = RealDate.parse(s + " GMT");
  return Number.isNaN(utc) ? t - hostOffset.call(new RealDate(t)) * 60000 : utc;
};
// A function, not a class: `Date()` without `new` must work. Declared under another name, since a function
// declaration named `Date` would be hoisted over `RealDate = Date` above.
function VirtualDate(year, month, day, hours, minutes, seconds, ms) {
  if (new.target === undefined) return new VirtualDate().toString();
  const n = arguments.length;
  const time = n === 0 ? __arenaNow()
    : n > 1 ? RealDate.UTC(...arguments)
    : typeof year === "string" ? parse(year)
    : year instanceof RealDate ? year.getTime() : year;
  return Reflect.construct(RealDate, [time], new.target);
}
Object.defineProperty(VirtualDate, "name", { value: "Date" });
VirtualDate.prototype = P;
Object.defineProperty(P, "constructor", { value: VirtualDate, writable: true, configurable: true });
VirtualDate.now = () => __arenaNow();
VirtualDate.parse = (text) => parse(text);
VirtualDate.UTC = RealDate.UTC;
for (const f of ["FullYear", "Month", "Date", "Hours", "Minutes", "Seconds", "Milliseconds"]) {
  P["get" + f] = P["getUTC" + f];
  P["set" + f] = P["setUTC" + f];
}
P.getDay = P.getUTCDay;
P.getYear = function () { return this.getUTCFullYear() - 1900; };
P.setYear = function (y) { y = Number(y); return this.setUTCFullYear(y >= 0 && y <= 99 ? 1900 + Math.trunc(y) : y); };
P.getTimezoneOffset = function () { return Number.isNaN(this.getTime()) ? NaN : 0; };
const days = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const pad = (n, w = 2) => String(n).padStart(w, "0");
const yearText = (d) => { const y = d.getUTCFullYear(); return y < 0 ? "-" + pad(-y, 4) : pad(y, 4); };
const valid = (d) => !Number.isNaN(d.getTime());
const dateText = (d) => days[d.getUTCDay()] + " " + months[d.getUTCMonth()] + " " + pad(d.getUTCDate()) + " " + yearText(d);
const timeText = (d) => pad(d.getUTCHours()) + ":" + pad(d.getUTCMinutes()) + ":" + pad(d.getUTCSeconds()) + " GMT+0000";
const localeDate = (d) => pad(d.getUTCMonth() + 1) + "/" + pad(d.getUTCDate()) + "/" + yearText(d);
const localeTime = (d) => {
  const h = d.getUTCHours();
  return pad((h + 11) % 12 + 1) + ":" + pad(d.getUTCMinutes()) + ":" + pad(d.getUTCSeconds()) + (h < 12 ? " AM" : " PM");
};
const formatter = (f) => function () { RealDate.prototype.getTime.call(this); return valid(this) ? f(this) : "Invalid Date"; };
P.toString = formatter((d) => dateText(d) + " " + timeText(d));
P.toDateString = formatter(dateText);
P.toTimeString = formatter(timeText);
P.toLocaleString = formatter((d) => localeDate(d) + ", " + localeTime(d));
P.toLocaleDateString = formatter(localeDate);
P.toLocaleTimeString = formatter(localeTime);
globalThis.Date = VirtualDate;
