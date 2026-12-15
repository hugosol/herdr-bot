import assert from 'node:assert/strict';
import test from 'node:test';
import { runCommand, runJson } from './sdk.mjs';

// S5: a trusted adapter may use a CLI without interpreting shell quoting or
// mistaking parseable stdout on a failed command for a successful receipt.
test('an adapter can read verbatim command output and only successful JSON receipts', async () => {
    const value = '目录 with "quotes" & %PATH%';
    const print = ['-e', 'process.stdout.write(process.argv[1])'];
    assert.equal(await runCommand(process.execPath, [...print, value]), value);
    assert.deepEqual(await runJson(process.execPath, [...print, '{"pid":731}']), { pid: 731 });
    await assert.rejects(runJson(process.execPath, [...print, 'not json']), SyntaxError);
    await assert.rejects(runJson(process.execPath, ['-e', 'console.log("{}"); process.exitCode = 5']), { code: 5 });
});
