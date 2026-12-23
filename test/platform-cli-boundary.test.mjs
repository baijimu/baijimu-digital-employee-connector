import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import test from 'node:test';

const read = path => readFile(new URL('../' + path, import.meta.url), 'utf8');
const manifest = JSON.parse(await read('connector.json'));

test('Bridge supplies platform authorization and no local project catalog is required', async () => {
  assert.equal(manifest.managedToolDependencies, undefined);
  assert.equal(manifest.configSchema.properties.projectsDirectory, undefined);
  assert(!manifest.methods.some(method => method.name === 'listProjects'));
  const operations = manifest.management.operations;
  for (const name of ['employeeBind', 'employeeUpdate', 'employeeWorkspaces', 'employeeAuthorize',
    'employeeConfigure', 'checkoutPlatformProject']) assert(!Object.hasOwn(operations, name));
  for (const match of (await read('ui/management.js')).matchAll(/'(employee[A-Z]\w+|accountRead)'/g)) {
    assert(Object.hasOwn(operations, match[1]), match[1]);
  }
  assert.doesNotMatch(await read('ui/index.html'), /<input|<select|<textarea/);
  assert.doesNotMatch(await read('src/employee.rs'), /load_shared_credential_store|machineCredentials|workspace-profiles|authorized_workspace_ids/);
});
