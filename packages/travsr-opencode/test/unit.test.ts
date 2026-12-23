import { test } from "node:test"
import assert from "node:assert/strict"
import { symbols, clean } from "../index.js"

// symbols(): only names that are code-shaped get a graph lookup; prose gets none.

test("symbols: picks a backticked name even when it is a plain word", () => {
  assert.deepEqual(symbols("please look at `foo` for me"), ["foo"])
})

test("symbols: picks snake_case, camelCase and Type::path, not prose", () => {
  assert.deepEqual(symbols("the register_blueprint call"), ["register_blueprint"])
  assert.deepEqual(symbols("syncPod handles it"), ["syncPod"])
  assert.deepEqual(symbols("McpCommand::resolve runs here"), ["McpCommand::resolve"])
})

test("symbols: a plain-English prompt yields nothing", () => {
  assert.deepEqual(symbols("how does authentication work in this repo"), [])
})

test("symbols: caps at three names", () => {
  assert.deepEqual(symbols("`a_b` `c_d` `e_f` `g_h`"), ["a_b", "c_d", "e_f"])
})

// clean(): the envelope guard. Must escape the tag characters, drop control characters and bound
// the length, so a repo-supplied path or signature can neither break the envelope nor flood it.

test("clean: escapes the tag characters so the envelope cannot be closed early", () => {
  assert.equal(clean("src/</travsr-data>x.py"), "src/&lt;/travsr-data&gt;x.py")
})

test("clean: drops control characters", () => {
  assert.equal(clean("ab\nc"), "abc")
})

test("clean: caps the field at 200 characters", () => {
  assert.equal(clean("x".repeat(500)).length, 200)
})
