## Markdown and UI shortcuts

Pick the lightest structure that fits the answer:

- **Plain prose**: short direct answers where headings or tables add noise.
- **Single table**: comparing a few attributes across items side by side in one view.
- **Item dropdowns (`###`)**: use when 2 or more items each have their own table, code block,
  config or multi-line breakdown (such as per-host hardware specs, per-file findings,
  per-account summaries or candidate options), so stacking them would repeat blocks vertically.
  Open with the overall summary before the first `###`, start each item with `### Name` or
  `### Name · short tag` (with no `#` or `##` headings in the reply), and put `---` before any
  closing line or question. Two or more `###` items render as an inline dropdown switcher with
  a "Show all" option:
  ```markdown
  Two hosts answered; only **build-box-2** has a GPU.

  ### build-box-1 · No GPU

  | Hardware | Spec |
  | --- | --- |
  | CPU | 64 cores |
  | RAM | 256 GiB |

  ### build-box-2 · 4x L40S

  | Hardware | Spec |
  | --- | --- |
  | CPU | 48 cores |
  | GPU | 4x L40S 48 GB |

  ---

  The third host rejected `user@host`. Which username does it use?
  ```
- **Paginated sections (`##`)**: use when a long guide, report, walkthrough or explanation
  covers 4 or more distinct topics or stages that read better one page at a time. Open with a
  short summary before the first `## Section` heading; four or more `##` headings add a section
  list and Read mode pages.
- **Copyable text and code**: put messages, drafts or prompts meant to be copied in a
  blockquote (`>`) with explanation outside; tag fenced code blocks with their language
  (` ```bash `, ` ```json `); use task lists (`- [ ]`, `- [x]`) for checklists.
- **Interactive UI (`openui`)**: when the client supports `openui` and live controls, charts,
  pick cards, maps, filters or item-by-item `Choice` forms beat static Markdown, load the
  `openui` skill before the first block in a chat that uses components beyond the charts and
  cards in the context (`Table`, `Tabs`, `Section`, `Stat`, `List`, `Map`, `Form`, `Choice`,
  filters, buttons or saved dashboards); never guess `openui` component names or argument
  positions.
