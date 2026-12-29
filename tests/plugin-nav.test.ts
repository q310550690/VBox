import test from 'node:test'
import assert from 'node:assert/strict'
import {
  applyPluginNavPrefs,
  movePluginNavKey,
  normalizePluginNavPrefs,
  pluginNavKey,
} from '../src/store/pluginNav.ts'

const entries = [
  { key: 'a', page: 'index.html', order: 10 },
  { key: 'b', page: 'index.html', order: 20 },
  { key: 'c', page: 'home', order: 30 },
]

const keyA = pluginNavKey('a', 'index.html')
const keyB = pluginNavKey('b', 'index.html')
const keyC = pluginNavKey('c', 'home')

test('normalizePluginNavPrefs 过滤非法值与重复项', () => {
  const prefs = normalizePluginNavPrefs({
    order: [' a ', 'a', 42, '', 'b'],
    hidden: 'bad',
    pinned: ['p', 'p'],
  })
  assert.deepEqual(prefs, { order: ['a', 'b'], hidden: [], pinned: ['p'] })
  assert.deepEqual(normalizePluginNavPrefs(null), { order: [], hidden: [], pinned: [] })
})

test('applyPluginNavPrefs 固定置顶、隐藏过滤并保留自定义顺序', () => {
  const rows = applyPluginNavPrefs(entries, {
    order: [keyC, keyA, keyB],
    hidden: [keyB],
    pinned: [keyC],
  })
  assert.deepEqual(
    rows.map((row) => ({
      key: row.entry.key,
      pinned: row.pinned,
      hidden: row.hidden,
    })),
    [
      { key: 'c', pinned: true, hidden: false },
      { key: 'a', pinned: false, hidden: false },
      { key: 'b', pinned: false, hidden: true },
    ],
  )
})

test('未记录 order 的新插件排在已排序插件之后', () => {
  const rows = applyPluginNavPrefs(entries, {
    order: [keyC],
    hidden: [],
    pinned: [],
  })
  assert.deepEqual(
    rows.map((row) => row.entry.key),
    ['c', 'a', 'b'],
  )
})

test('movePluginNavKey 支持拖到目标前/后且不丢键', () => {
  const start = [keyA, keyB, keyC]
  assert.deepEqual(movePluginNavKey(start, keyC, keyA, false), [keyC, keyA, keyB])
  assert.deepEqual(movePluginNavKey(start, keyA, keyC, true), [keyB, keyC, keyA])
  assert.deepEqual(movePluginNavKey(start, keyA, keyA, true), start)
  assert.deepEqual(movePluginNavKey(start, keyA, 'missing', false), start)
})
