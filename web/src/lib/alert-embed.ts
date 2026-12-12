// The Discord embed the daemon builds for an alert, mirrored here so the
// settings dialog can show a live preview. Keep this in step with
// `crates/ferrite-daemon/src/alerts.rs`.

export interface EmbedStyle {
  title: string;
  description: string;
  footer: string;
  fields: string[];
  thumbnail: string;
  errorColor: string;
  restartColor: string;
  otherColor: string;
}

export const FIELD_LABELS = [
  { id: "app", label: "App" },
  { id: "event", label: "Event" },
  { id: "code", label: "Exit code" },
  { id: "host", label: "Host" },
] as const;

export const PLACEHOLDERS = ["{app}", "{event}", "{code}", "{message}", "{host}", "{id}", "{time}"];

export const DEFAULT_STYLE: EmbedStyle = {
  title: "{app} · {event}",
  description: "{message}",
  footer: "Ferrite",
  fields: ["app", "event", "code", "host"],
  thumbnail: "",
  errorColor: "#e5484d",
  restartColor: "#f5a524",
  otherColor: "#5b8def",
};

const MAX_TITLE = 256;
const MAX_TEXT = 3500;

export interface EmbedSample {
  id: number;
  name: string;
  event: string;
  code: number | null;
  message: string;
  host: string;
}

export interface EmbedPreview {
  color: string;
  title: string;
  description: string;
  footer: string;
  thumbnail: string;
  fields: { label: string; value: string }[];
}

function template(values: Record<string, string>, key: string, fallback: string): string {
  const value = values[key];
  return value === undefined ? fallback : value.trim();
}

function color(values: Record<string, string>, key: string, fallback: string): string {
  const value = (values[key] ?? "").trim();
  const hex = value.replace(/^#/, "").replace(/^0x/i, "");
  return /^[0-9a-f]{6}$/i.test(hex) ? `#${hex.toLowerCase()}` : fallback;
}

function fields(values: Record<string, string>): string[] {
  const raw = values["alert:embed:fields"];
  if (raw === undefined) return [...DEFAULT_STYLE.fields];
  const out: string[] = [];
  for (const part of raw.split(/[,\s]+/)) {
    const name = part.trim().toLowerCase();
    const id =
      name === "name"
        ? "app"
        : name === "exit" || name === "exit-code" || name === "exit_code"
          ? "code"
          : name;
    if ((id === "app" || id === "event" || id === "code" || id === "host") && !out.includes(id)) {
      out.push(id);
    }
  }
  return out;
}

export function readStyle(values: Record<string, string>): EmbedStyle {
  return {
    title: template(values, "alert:embed:title", DEFAULT_STYLE.title),
    description: template(values, "alert:embed:description", DEFAULT_STYLE.description),
    footer: template(values, "alert:embed:footer", DEFAULT_STYLE.footer),
    fields: fields(values),
    thumbnail: template(values, "alert:embed:thumbnail", ""),
    errorColor: color(values, "alert:embed:color:error", DEFAULT_STYLE.errorColor),
    restartColor: color(values, "alert:embed:color:restart", DEFAULT_STYLE.restartColor),
    otherColor: color(values, "alert:embed:color:other", DEFAULT_STYLE.otherColor),
  };
}

export function styleSettings(style: EmbedStyle): [string, string][] {
  const hex = (value: string) => value.replace(/^#/, "").toUpperCase();
  return [
    ["alert:embed:title", style.title],
    ["alert:embed:description", style.description],
    ["alert:embed:footer", style.footer],
    ["alert:embed:fields", style.fields.join(",")],
    ["alert:embed:thumbnail", style.thumbnail.trim()],
    ["alert:embed:color:error", hex(style.errorColor)],
    ["alert:embed:color:restart", hex(style.restartColor)],
    ["alert:embed:color:other", hex(style.otherColor)],
  ];
}

function fill(text: string, sample: EmbedSample, time: string): string {
  return text.replace(/\{([a-z]+)\}/g, (whole, name: string) => {
    switch (name) {
      case "app":
      case "name":
        return sample.name;
      case "event":
        return sample.event;
      case "code":
        return sample.code === null ? "" : String(sample.code);
      case "message":
        return sample.message;
      case "host":
        return sample.host;
      case "id":
        return String(sample.id);
      case "time":
      case "timestamp":
        return time;
      default:
        return whole;
    }
  });
}

function clip(text: string, max: number): string {
  const chars = [...text];
  return chars.length <= max ? text : `${chars.slice(0, max - 1).join("")}…`;
}

export function colorFor(style: EmbedStyle, event: string): string {
  if (event === "error" || event === "health-failed") return style.errorColor;
  if (event === "restart" || event === "memory-restart") return style.restartColor;
  return style.otherColor;
}

export function renderEmbed(style: EmbedStyle, sample: EmbedSample, time: string): EmbedPreview {
  const fields: { label: string; value: string }[] = [];
  const rawThumbnail = fill(style.thumbnail, sample, time).trim();
  for (const name of style.fields) {
    if (name === "app") fields.push({ label: "App", value: clip(sample.name, MAX_TITLE) });
    if (name === "event") fields.push({ label: "Event", value: clip(sample.event, MAX_TITLE) });
    if (name === "code" && sample.code !== null) fields.push({ label: "Exit code", value: String(sample.code) });
    if (name === "host") fields.push({ label: "Host", value: clip(sample.host, MAX_TITLE) });
  }
  return {
    color: colorFor(style, sample.event),
    title: clip(fill(style.title, sample, time).trim(), MAX_TITLE),
    description: clip(fill(style.description, sample, time).trim(), MAX_TEXT),
    footer: clip(fill(style.footer, sample, time).trim(), MAX_TITLE),
    // The daemon drops an image that is not a web URL, because Discord would
    // reject the whole message.
    thumbnail: /^https?:\/\//i.test(rawThumbnail) ? rawThumbnail : "",
    fields,
  };
}
