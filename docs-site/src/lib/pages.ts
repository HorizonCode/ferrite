// One entry per published page, in sidebar order.
export interface DocPage {
  slug: string;
  file: string;
  label: string;
  section: string;
}

export const pages: DocPage[] = [
  { slug: "index", file: "README.md", label: "Overview", section: "Start here" },
  {
    slug: "installation",
    file: "INSTALLATION.md",
    label: "Install",
    section: "Start here",
  },
  {
    slug: "features",
    file: "docs/features.md",
    label: "All features",
    section: "Start here",
  },
  {
    slug: "migration",
    file: "docs/migration.md",
    label: "Migrating from PM2",
    section: "Start here",
  },
  { slug: "commands", file: "docs/commands.md", label: "Commands", section: "Reference" },
  {
    slug: "ecosystem",
    file: "docs/ecosystem.md",
    label: "Ecosystem files",
    section: "Reference",
  },
  { slug: "containers", file: "docs/containers.md", label: "Containers", section: "Reference" },
  { slug: "modules", file: "docs/modules.md", label: "Modules", section: "Reference" },
  { slug: "clients", file: "docs/clients.md", label: "Clients", section: "Reference" },
  { slug: "deploy", file: "docs/deploy.md", label: "Deploy", section: "Reference" },
  {
    slug: "architecture",
    file: "docs/architecture.md",
    label: "Architecture",
    section: "Internals",
  },
  { slug: "ipc", file: "docs/ipc.md", label: "IPC protocol", section: "Internals" },
  {
    slug: "compatibility",
    file: "COMPATIBILITY.md",
    label: "PM2 compatibility",
    section: "Internals",
  },
];

/** Sections of the sidebar, in order. */
export const sections: string[] = [...new Set(pages.map((page) => page.section))];

/** Every page of one sidebar section. */
export function pagesIn(section: string): DocPage[] {
  return pages.filter((page) => page.section === section);
}

/** One page by its file name on disk. */
export function pageByFile(file: string): DocPage | undefined {
  return pages.find((page) => page.file === file);
}

/** The one page of the site with this slug. */
export function pageBySlug(slug: string): DocPage | undefined {
  return pages.find((page) => page.slug === slug);
}
