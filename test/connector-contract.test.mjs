import { test } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
const manifest = JSON.parse(fs.readFileSync(new URL('../connector.json', import.meta.url)));
const pkg = JSON.parse(fs.readFileSync(new URL('../package.json', import.meta.url)));
test('release identity and operation paths agree', () => {
  assert.equal(manifest.version, pkg.version);
  assert.equal(manifest.source.revision, `v${pkg.version}`);
  assert.equal(new Set(manifest.methods.map(m => m.name)).size, manifest.methods.length);
  for (const method of manifest.methods) assert.equal(method.path, `/invoke/${method.name}`);
  assert.equal(manifest.runtime.processOwnership, 'host');
  assert.equal(manifest.transport.baseUrl, manifest.management.baseUrl);
});
test('employee has an independent app identity', () => {
  assert.equal(manifest.appId, 'digital-employee-connector');
  assert.equal(manifest.source.repo, 'baijimu/baijimu-digital-employee-connector');
  assert(manifest.methods.some(m => m.name === 'startThread'));
});

test('emergency stop is local and workspace isolation is never a remote override', () => {
  assert.deepEqual(manifest.management.operations.employeeStop, {
    method: 'POST', path: '/management/employee/stop',
  });
  for (const method of manifest.methods) {
    assert.notEqual(method.name, 'employeeStop');
    assert.doesNotMatch(JSON.stringify(method.input_schema), /"gitWorktree"|"sandboxPolicy"|"approvalPolicy"/);
  }
});

test('device consent needs a local operation and device login is read-only', () => {
  const operations = manifest.management.operations;
  assert.deepEqual(operations.employeeEnable, {method: 'POST', path: '/management/employee/enable'});
  assert.deepEqual(Object.keys(operations).filter(k => k.startsWith('account')), ['accountRead']);
  assert(!manifest.methods.some(m => /bind|account|login|logout/i.test(m.name)));
});
