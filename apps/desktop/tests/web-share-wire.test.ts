import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { decode, encode } from "@msgpack/msgpack";
import { copiedUntil, shareAnswer, shareRequest } from "../src/web/share-wire.ts";

const ID = "01234567-89ab-cdef-0123-456789abcdef";
const fixture = (name: string) => decode(new Uint8Array(readFileSync(new URL(`../../../crates/proto/tests/wire/named/${name}.request`, import.meta.url)))) as unknown[];

/// Each command with the arguments that make the server's fixtures, in their order.
const SENT: [fixture: string, command: string, args: Record<string, unknown>[]][] = [
  ["570-PreviewShare", "preview_share", [{ session: ID }]],
  ["571-MakeShare", "make_share", [{ session: ID, person: ID, digest: "0123abcd" }, { session: ID, person: null, digest: "0123abcd" }]],
  ["572-ListShares", "list_shares", [{}]],
  ["573-CancelShare", "cancel_share", [{ id: ID }]],
  ["574-ListShareRequests", "list_share_requests", [{}]],
  ["575-AnswerShareRequest", "answer_share_request", [{ id: ID, approve: true, saveAs: "text" }, { id: ID, approve: false, saveAs: null }]],
  ["576-ListSharePeople", "list_share_people", [{}]],
  ["577-RemoveSharePerson", "remove_share_person", [{ id: ID }]],
  ["578-OpenShare", "open_share", [{ link: "secret-1234" }]],
  ["579-ListIncomingShares", "list_incoming_shares", [{ copyOf: ID }, { copyOf: null }]],
  ["580-AnswerIncomingShare", "answer_incoming_share", [{ id: ID, add: true }, { id: ID, add: false }]],
];

test("the web app sends each sharing request as the server's fixtures hold it", () => {
  const plain = (value: unknown) => JSON.parse(JSON.stringify(value, (_, part: unknown) => part instanceof Uint8Array ? [...part] : part)) as unknown;

  for (const [name, command, args] of SENT) {
    const requests = args.map(each => shareRequest(command, each));
    assert.deepEqual(requests.map(request => request?.op), args.map(() => name.slice(4)), name);
    assert.deepEqual(plain(requests.map(request => decode(encode(request?.payload)))), plain(fixture(name)), name);
  }
  assert.throws(() => shareRequest("cancel_share", { id: "none" }));
});

test("an answer's IDs come back as text", () => {
  const id = (fixture("573-CancelShare")[0] as { id: Uint8Array }).id;
  assert.deepEqual(shareAnswer(decode(encode([{ id, share_id: id, title: "Trip" }]))), [{ id: ID, share_id: ID, title: "Trip" }]);
  assert.equal(shareAnswer(null), null);
});

test("the end of the copied messages is found from the newest page back", async () => {
  const turn = (id: number, copied: boolean) => ({ revision: { id }, copied, entries: [[0, "said", id * 10, null], [1, "reply", id * 10 + 1, [], null, "", ""]] });
  const pages = [{ turns: [turn(3, false), turn(4, false)], more: true }, { turns: [turn(1, true), turn(2, true)], more: false }];
  const asked: unknown[] = [];
  assert.equal(await copiedUntil(ID, async (_, payload) => { asked.push(payload.before); return pages[asked.length - 1]; }), 21);
  assert.deepEqual(asked, [null, 3]);
  assert.equal(await copiedUntil(ID, async () => ({ turns: [turn(1, false)], more: false })), null);
  // A server that says there is more and gives no older turn is not asked for ever.
  await assert.rejects(copiedUntil(ID, async () => ({ turns: [], more: true })));
  await assert.rejects(copiedUntil(ID, async () => ({ turns: [turn(5, false)], more: true })));
});
