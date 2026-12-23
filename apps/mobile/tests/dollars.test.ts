import assert from "node:assert/strict";
import { test } from "node:test";
import { dollars } from "../dollars.ts";

test("prices stay text and math keeps its dollars", () => {
  assert.equal(
    dollars("It costs $5 today and $10 tomorrow"),
    "It costs \\$5 today and \\$10 tomorrow",
  );
  assert.equal(dollars("$x$ costs $5"), "$x$ costs \\$5");
  assert.equal(dollars("$$a$$ and \\$3"), "$$a$$ and \\$3");
});

test("the other delimiters become dollars", () => {
  assert.equal(dollars("so \\(a^2\\) is"), "so $a^2$ is");
  assert.equal(dollars("\\[\na = b\n\\]"), "$$\na = b\n$$");
});

test("code is left alone", () => {
  for (const code of [
    "run `echo $A $B` now",
    "``a ` $5``",
    "```sh\necho $HOME \\(x\\)\n```",
    "```sh\nstill arriving $1",
  ])
    assert.equal(dollars(code), code);
});
