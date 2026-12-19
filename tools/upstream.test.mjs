import { test } from 'node:test'
import assert from 'node:assert/strict'
import { latest, track } from './upstream.mjs'
const dir = name => ({ type: 'dir', name })

test('compares four components numerically, ignores non-versions', () => {
  assert.equal(latest(['26.9.9.999', '26.10.0.1', '26.10.0.10', '27.0.0.1-beta'].map(dir)), '26.10.0.10')
  assert.throws(() => latest([]))
  assert.throws(() => latest(Array(1000).fill(dir('99.9.9.9'))))
})

test('only new versions create issues, including when a previous issue is closed', async () => {
  const issues = []
  let current = '26.11.3.960'
  const request = async (path, body) => {
    if (path.startsWith('microsoft/')) return [dir(current)]
    if (body) issues.push({ ...body, state: 'closed' })
    else return issues
  }
  await track(request, true)
  current = '26.11.3.961'
  await track(request)
  assert.equal(issues.length, 0)
  await track(request, true)
  await track(request, true)
  assert.equal(issues.length, 1)
  assert.ok(issues[0].title.endsWith(current))
})
