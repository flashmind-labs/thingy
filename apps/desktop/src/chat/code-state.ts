// Pure domain model and helpers for inline code snippets (< 15 lines) and
// right-panel code artifacts (15+ lines).

/// Minimum line count at which a fenced code block renders as a right-panel artifact card.
export const ARTIFACT_MIN_LINES = 15;

export interface CodeBlockSpec {
  id: string;
  title: string;
  language: string;
  source: string;
  lines: number;
}

const LANGUAGE_ALIASES: Record<string, string> = {
  rs: "rust",
  ts: "typescript",
  mts: "typescript",
  cts: "typescript",
  js: "javascript",
  mjs: "javascript",
  cjs: "javascript",
  py: "python",
  rb: "ruby",
  sh: "bash",
  zsh: "bash",
  shell: "bash",
  console: "bash",
  yml: "yaml",
  md: "markdown",
  htm: "html",
  xhtml: "html",
  kt: "kotlin",
  cs: "csharp",
  "c++": "cpp",
  cxx: "cpp",
  hpp: "cpp",
  h: "c",
  objc: "objectivec",
  "objective-c": "objectivec",
  gql: "graphql",
  patch: "diff",
  text: "plaintext",
  txt: "plaintext",
  plain: "plaintext",
};

const LANGUAGE_LABELS: Record<string, string> = {
  rust: "Rust",
  typescript: "TypeScript",
  tsx: "TSX",
  javascript: "JavaScript",
  jsx: "JSX",
  python: "Python",
  bash: "Shell",
  json: "JSON",
  jsonl: "JSONL",
  toml: "TOML",
  ini: "INI",
  yaml: "YAML",
  sql: "SQL",
  go: "Go",
  c: "C",
  cpp: "C++",
  csharp: "C#",
  java: "Java",
  kotlin: "Kotlin",
  swift: "Swift",
  ruby: "Ruby",
  php: "PHP",
  html: "HTML",
  xml: "XML",
  css: "CSS",
  scss: "SCSS",
  less: "Less",
  graphql: "GraphQL",
  markdown: "Markdown",
  diff: "Diff",
  lua: "Lua",
  r: "R",
  perl: "Perl",
  makefile: "Makefile",
  wasm: "WebAssembly",
  objectivec: "Objective-C",
  plaintext: "Text",
};

const LANGUAGE_EXTENSIONS: Record<string, string> = {
  rust: "rs",
  typescript: "ts",
  tsx: "tsx",
  javascript: "js",
  jsx: "jsx",
  python: "py",
  bash: "sh",
  json: "json",
  jsonl: "jsonl",
  toml: "toml",
  ini: "ini",
  yaml: "yaml",
  sql: "sql",
  go: "go",
  c: "c",
  cpp: "cpp",
  csharp: "cs",
  java: "java",
  kotlin: "kt",
  swift: "swift",
  ruby: "rb",
  php: "php",
  html: "html",
  xml: "xml",
  css: "css",
  scss: "scss",
  less: "less",
  graphql: "graphql",
  markdown: "md",
  diff: "diff",
  lua: "lua",
  r: "r",
  perl: "pl",
  makefile: "mk",
  wasm: "wat",
  objectivec: "m",
  plaintext: "txt",
};

/// Fences rendered by Thingy's own visual runtimes, never as code blocks.
export function isSpecialFence(rawLanguage: string): boolean {
  return /^(openui|openui-lang|mermaid|svg|3d|scene3d)(?:$|-)/i.test(rawLanguage.trim());
}

/// Extracts and normalizes a code language tag from a `<code>` element's class attribute.
export function codeLanguageFromClass(className: string): string {
  const match = /(?:^|\s)language-([^\s]+)/i.exec(className);
  const raw = match?.[1]?.trim().toLowerCase() ?? "";
  return normalizeLanguage(raw);
}

/// Maps a file extension (such as `rs` or `ts`) to a normalized language identifier.
export function languageForExtension(extension: string): string {
  return normalizeLanguage(extension.replace(/^\./, "").trim().toLowerCase());
}

function normalizeLanguage(raw: string): string {
  if (!raw) return "";
  return LANGUAGE_ALIASES[raw] ?? raw;
}

/// Human-readable label for `language`, such as `Rust` or `TypeScript`.
export function languageLabel(language: string): string {
  if (!language) return "Code";
  return LANGUAGE_LABELS[language] ?? (language.length <= 4 ? language.toUpperCase() : language[0].toUpperCase() + language.slice(1));
}

/// File extension used when saving a snippet of `language` to Downloads.
export function extensionForLanguage(language: string): string {
  return LANGUAGE_EXTENSIONS[language] ?? (/^[a-z0-9]{1,8}$/.test(language) ? language : "txt");
}

/// Strips a single trailing newline that Markdown parsers include before the closing fence.
export function normalizeCodeSource(raw: string): string {
  return raw.endsWith("\n") ? raw.slice(0, -1) : raw;
}

/// Number of lines in `source` (0 for empty text).
export function countCodeLines(source: string): number {
  const clean = normalizeCodeSource(source);
  return clean.length === 0 ? 0 : clean.split("\n").length;
}

/// Whether `source` crosses the 15-line threshold to render as a right-panel code artifact.
export function isCodeArtifact(source: string): boolean {
  return countCodeLines(source) >= ARTIFACT_MIN_LINES;
}

const FILE_COMMENT = /^\s*(?:\/\/+|#+|--+|\/\*+|<!--)\s*([A-Za-z0-9_./-]+\.[A-Za-z0-9]{1,10})\s*(?:\*\/|-->)?\s*$/;
const DECLARATION_PATTERNS: readonly RegExp[] = [
  /^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)\b/m,
  /^\s*(?:pub(?:\([^)]*\))?\s+)?(?:struct|enum|trait|mod|type)\s+([A-Za-z_][A-Za-z0-9_]*)\b/m,
  /^\s*impl(?:<[^>]*>)?\s+(?:[A-Za-z0-9_:<>]+\s+for\s+)?([A-Za-z_][A-Za-z0-9_]*)\b/m,
  /^\s*(?:export\s+)?(?:default\s+)?(?:async\s+)?function\s+([A-Za-z_$][A-Za-z0-9_$]*)\b/m,
  /^\s*(?:export\s+)?(?:default\s+)?(?:abstract\s+)?(?:class|interface|type|enum)\s+([A-Za-z_$][A-Za-z0-9_$]*)\b/m,
  /^\s*(?:async\s+)?def\s+([A-Za-z_][A-Za-z0-9_]*)\b/m,
  /^\s*class\s+([A-Za-z_][A-Za-z0-9_]*)\b/m,
  /^\s*func\s+(?:\([^)]*\)\s*)?([A-Za-z_][A-Za-z0-9_]*)\b/m,
  /^\s*CREATE\s+(?:OR\s+REPLACE\s+)?(?:TABLE|VIEW|FUNCTION|INDEX)\s+(?:IF\s+NOT\s+EXISTS\s+)?([A-Za-z0-9_."`]+)\b/im,
];

/// Picks a concise display title for a code block: an explicit leading file comment,
/// the top declaration name, or `<Language> snippet`.
export function inferCodeTitle(source: string, language: string): string {
  const clean = normalizeCodeSource(source);
  const firstLines = clean.split("\n", 3);

  for (const line of firstLines) {
    const match = FILE_COMMENT.exec(line);
    if (match?.[1]) return match[1];
  }

  for (const pattern of DECLARATION_PATTERNS) {
    const match = pattern.exec(clean);
    const symbol = match?.[1]?.replace(/["`]/g, "");
    if (symbol) return symbol;
  }

  const label = languageLabel(language);
  return label === "Code" ? "Code snippet" : `${label} snippet`;
}

/// Filename with extension for saving a code block to Downloads.
export function codeDownloadName(title: string, language: string): string {
  const base = title.split("/").pop()?.replace(/[^A-Za-z0-9._ -]/g, "").trim() || "snippet";
  if (/\.[A-Za-z0-9]{1,10}$/.test(base)) return base;
  return `${base.replace(/\s+/g, "-").toLowerCase()}.${extensionForLanguage(language)}`;
}
