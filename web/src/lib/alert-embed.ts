// The Discord embed the daemon builds for an alert, mirrored here so the
// settings dialog can show a live preview. Keep this in step with
// `crates/ferrite-card/src/lib.rs` and `crates/ferrite-daemon/src/alerts.rs`.

/** The four fields Ferrite fills in itself. */
export const BUILTINS = [
  { id: "app", label: "App" },
  { id: "event", label: "Event" },
  { id: "code", label: "Exit code" },
  { id: "host", label: "Host" },
] as const;

export type BuiltinId = (typeof BUILTINS)[number]["id"];

export const PLACEHOLDERS = ["{app}", "{event}", "{code}", "{message}", "{host}", "{id}", "{time}"];

export type ImageMode = "off" | "card" | "url";

export interface CustomField {
  label: string;
  value: string;
}

export interface EmbedStyle {
  author: string;
  authorIcon: string;
  authorUrl: string;
  title: string;
  titleUrl: string;
  description: string;
  builtins: BuiltinId[];
  custom: CustomField[];
  thumbnail: string;
  imageMode: ImageMode;
  imageUrl: string;
  footer: string;
  footerIcon: string;
  timestamp: boolean;
  errorColor: string;
  restartColor: string;
  otherColor: string;
  /** `1200x400`. */
  cardSize: string;
  cardBackground: string;
  /** Empty means the colour of the event. */
  cardAccent: string;
}

export const DEFAULT_STYLE: EmbedStyle = {
  author: "",
  authorIcon: "",
  authorUrl: "",
  title: "{app} · {event}",
  titleUrl: "",
  description: "{message}",
  builtins: ["app", "event", "code", "host"],
  custom: [],
  thumbnail: "",
  imageMode: "card",
  imageUrl: "",
  footer: "Ferrite",
  footerIcon: "",
  timestamp: true,
  errorColor: "#e5484d",
  restartColor: "#f5a524",
  otherColor: "#5b8def",
  cardSize: "1200x400",
  cardBackground: "#19191d",
  cardAccent: "",
};

export const DEFAULT_CARD_BACKGROUND = "#19191d";

const MAX_TITLE = 256;
const MAX_TEXT = 3500;
const MAX_FIELD = 1024;
/** A field with a longer value gets its own line, as the daemon decides. */
const INLINE_MAX = 60;

export interface EmbedSample {
  id: number;
  name: string;
  event: string;
  code: number | null;
  message: string;
  host: string;
}

export interface EmbedPreviewField {
  label: string;
  value: string;
  inline: boolean;
}

export interface EmbedPreview {
  color: string;
  author: string;
  authorIcon: string;
  authorUrl: string;
  title: string;
  titleUrl: string;
  description: string;
  thumbnail: string;
  /** Set when the design shows a picture the user hosts. */
  imageUrl: string;
  /** True when the daemon draws the card for this design. */
  card: boolean;
  fields: EmbedPreviewField[];
  footer: string;
  footerIcon: string;
  timestamp: boolean;
}

function template(values: Record<string, string>, key: string, fallback: string): string {
  const value = values[key];
  return value === undefined ? fallback : value.trim();
}

function color(values: Record<string, string>, key: string, fallback: string): string {
  const hex = hexOf(values[key] ?? "");
  return hex ? `#${hex}` : fallback;
}

function hexOf(value: string): string {
  const hex = value.trim().replace(/^#/, "").replace(/^0x/i, "");
  return /^[0-9a-f]{6}$/i.test(hex) ? hex.toLowerCase() : "";
}

function flag(values: Record<string, string>, key: string, fallback: boolean): boolean {
  const value = values[key];
  if (value === undefined) return fallback;
  return !["false", "0", "no", "off", ""].includes(value.trim().toLowerCase());
}

function builtin(name: string): BuiltinId | null {
  const key = name.trim().toLowerCase();
  if (key === "app" || key === "name") return "app";
  if (key === "event") return "event";
  if (key === "code" || key === "exit" || key === "exit-code" || key === "exit_code") return "code";
  if (key === "host") return "host";
  return null;
}

export interface FieldList {
  builtins: BuiltinId[];
  custom: CustomField[];
}

/** Read `app, event; Label={value}` into the parts the editor shows. */
export function parseFields(raw: string): FieldList {
  const builtins: BuiltinId[] = [];
  const custom: CustomField[] = [];
  for (const part of raw.split(/[;\n]/)) {
    const text = part.trim();
    if (!text) continue;
    const split = text.indexOf("=");
    if (split >= 0) {
      const label = text.slice(0, split).trim();
      const value = text.slice(split + 1).trim();
      if (label && value) custom.push({ label, value });
      continue;
    }
    for (const item of text.split(",")) {
      const id = builtin(item);
      if (id && !builtins.includes(id)) builtins.push(id);
    }
  }
  return { builtins, custom };
}

/** The `alert:embed:fields` value for these parts. */
export function fieldsSetting(style: EmbedStyle): string {
  return [...style.builtins, ...style.custom.map((field) => `${field.label}=${field.value}`)].join(
    ";",
  );
}

export function readStyle(values: Record<string, string>): EmbedStyle {
  const fields = parseFields(values["alert:embed:fields"] ?? "app,event,code,host");
  const image = template(values, "alert:embed:image", "card").trim();
  // Compare lower case, but keep the case of a URL: paths are case sensitive.
  const keyword = image.toLowerCase();
  let imageMode: ImageMode = "off";
  let imageUrl = "";
  if (keyword === "card" || keyword === "canvas" || keyword === "banner") {
    imageMode = "card";
  } else if (/^https?:\/\//i.test(image)) {
    imageMode = "url";
    imageUrl = image;
  }
  return {
    author: template(values, "alert:embed:author", ""),
    authorIcon: template(values, "alert:embed:author:icon", ""),
    authorUrl: template(values, "alert:embed:author:url", ""),
    title: template(values, "alert:embed:title", DEFAULT_STYLE.title),
    titleUrl: template(values, "alert:embed:url", ""),
    description: template(values, "alert:embed:description", DEFAULT_STYLE.description),
    builtins: fields.builtins,
    custom: fields.custom,
    thumbnail: template(values, "alert:embed:thumbnail", ""),
    imageMode,
    imageUrl,
    footer: template(values, "alert:embed:footer", DEFAULT_STYLE.footer),
    footerIcon: template(values, "alert:embed:footer:icon", ""),
    timestamp: flag(values, "alert:embed:timestamp", true),
    errorColor: color(values, "alert:embed:color:error", DEFAULT_STYLE.errorColor),
    restartColor: color(values, "alert:embed:color:restart", DEFAULT_STYLE.restartColor),
    otherColor: color(values, "alert:embed:color:other", DEFAULT_STYLE.otherColor),
    cardSize: template(values, "alert:embed:card:size", DEFAULT_STYLE.cardSize),
    cardBackground: color(
      values,
      "alert:embed:card:background",
      DEFAULT_STYLE.cardBackground,
    ),
    cardAccent: hexOf(values["alert:embed:card:accent"] ?? "")
      ? `#${hexOf(values["alert:embed:card:accent"] ?? "")}`
      : "",
  };
}

export function styleSettings(style: EmbedStyle): [string, string][] {
  const hex = (value: string) => value.replace(/^#/, "").toUpperCase();
  const image =
    style.imageMode === "url" ? style.imageUrl.trim() || "off" : style.imageMode;
  return [
    ["alert:embed:author", style.author],
    ["alert:embed:author:icon", style.authorIcon.trim()],
    ["alert:embed:author:url", style.authorUrl.trim()],
    ["alert:embed:title", style.title],
    ["alert:embed:url", style.titleUrl.trim()],
    ["alert:embed:description", style.description],
    ["alert:embed:fields", fieldsSetting(style)],
    ["alert:embed:thumbnail", style.thumbnail.trim()],
    ["alert:embed:image", image],
    ["alert:embed:timestamp", style.timestamp ? "true" : "false"],
    ["alert:embed:footer", style.footer],
    ["alert:embed:footer:icon", style.footerIcon.trim()],
    ["alert:embed:color:error", hex(style.errorColor)],
    ["alert:embed:color:restart", hex(style.restartColor)],
    ["alert:embed:color:other", hex(style.otherColor)],
    ["alert:embed:card:size", style.cardSize.trim() || DEFAULT_STYLE.cardSize],
    ["alert:embed:card:background", hex(style.cardBackground)],
    ["alert:embed:card:accent", style.cardAccent ? hex(style.cardAccent) : ""],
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

function webUrl(value: string): string {
  return /^https?:\/\//i.test(value.trim()) ? value.trim() : "";
}

export function colorFor(style: EmbedStyle, event: string): string {
  if (event === "error" || event === "health-failed") return style.errorColor;
  if (event === "restart" || event === "memory-restart") return style.restartColor;
  return style.otherColor;
}

export function renderEmbed(style: EmbedStyle, sample: EmbedSample, time: string): EmbedPreview {
  const fields: EmbedPreviewField[] = [];
  const add = (label: string, value: string) => {
    const text = clip(fill(value, sample, time).trim(), MAX_FIELD);
    if (!text) return;
    fields.push({ label, value: text, inline: [...text].length <= INLINE_MAX });
  };
  for (const id of style.builtins) {
    if (id === "app") add("App", sample.name);
    if (id === "event") add("Event", sample.event);
    if (id === "code" && sample.code !== null) add("Exit code", String(sample.code));
    if (id === "host") add("Host", sample.host);
  }
  for (const field of style.custom) {
    add(clip(fill(field.label, sample, time).trim(), MAX_TITLE), field.value);
  }
  const thumbnail = webUrl(fill(style.thumbnail, sample, time));
  return {
    color: colorFor(style, sample.event),
    author: clip(fill(style.author, sample, time).trim(), MAX_TITLE),
    authorIcon: webUrl(fill(style.authorIcon, sample, time)),
    authorUrl: webUrl(fill(style.authorUrl, sample, time)),
    title: clip(fill(style.title, sample, time).trim(), MAX_TITLE),
    titleUrl: webUrl(fill(style.titleUrl, sample, time)),
    description: clip(fill(style.description, sample, time).trim(), MAX_TEXT),
    // The daemon drops an image that is not a web URL, because Discord would
    // reject the whole message.
    thumbnail,
    imageUrl: style.imageMode === "url" ? webUrl(fill(style.imageUrl, sample, time)) : "",
    card: style.imageMode === "card",
    fields,
    footer: clip(fill(style.footer, sample, time).trim(), MAX_TITLE),
    footerIcon: webUrl(fill(style.footerIcon, sample, time)),
    timestamp: style.timestamp,
  };
}
