// The desktop's `dollar_delimiters` (`core/src/chat/markdown.rs`), for the
// phone's Markdown: `\(x\)` and `\[x\]` become the `$x$` and `$$x$$` it
// knows, and dollars that are prices become plain text.

/// Fenced blocks and code spans, which stay as they are, then the math.
const PARTS =
  /(^ {0,3}(`{3,}|~{3,})[^\n]*\n[^]*?(?:^ {0,3}\2[`~]*[ \t]*$|(?![^]))|(?<!`)(`+)(?!`)[^]*?(?<!`)\3(?!`))|\\\(([^]*?)\\\)|\\\[([^]*?)\\\]|(\$\$[^]*?\$\$)/gm;

/// Pairs single dollars as Pandoc does and escapes the ones left over. An
/// opening one has no space after it; a closing one has no space before it
/// and no digit after it.
function prices(text: string) {
  return text
    .split("\n")
    .map((line) => {
      const at = [...line.matchAll(/(?<![\\$])\$(?!\$)/g)].map((m) => m.index);
      const lone: number[] = [];
      for (let i = 0; i < at.length; i++) {
        const opens = /\S/.test(line[at[i] + 1] ?? "");
        const close = opens
          ? at.findIndex(
              (d, j) =>
                j > i &&
                /\S/.test(line[d - 1]) &&
                !/\d/.test(line[d + 1] ?? ""),
            )
          : -1;
        if (close < 0) lone.push(at[i]);
        else i = close;
      }
      return lone.reduceRight(
        (out, d) => out.slice(0, d) + "\\" + out.slice(d),
        line,
      );
    })
    .join("\n");
}

export function dollars(markdown: string) {
  if (!/[$\\]/.test(markdown)) return markdown;

  let out = "",
    from = 0;
  for (const part of markdown.matchAll(PARTS)) {
    const [whole, code, , , inline, display] = part;
    out += prices(markdown.slice(from, part.index));
    from = part.index + whole.length;
    if (code !== undefined) out += code;
    else if (inline !== undefined) out += "$" + inline.trim() + "$";
    else if (display !== undefined) out += "$$" + display + "$$";
    else out += whole;
  }
  return out + prices(markdown.slice(from));
}
