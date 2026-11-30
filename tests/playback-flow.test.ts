import test from 'node:test'
import assert from 'node:assert/strict'
import {
  canStep,
  createPlaybackFlow,
  decideAdvance,
  resumedPosition,
  stepEpisode,
  type AdvanceContext,
} from '../src/services/playback-flow.ts'

const base: AdvanceContext = {
  status: 'playing',
  position: 0,
  loop: false,
  outroSec: null,
  canGoNext: false,
  outroFired: false,
}

test('stepEpisode 边界', () => {
  assert.equal(stepEpisode(0, 3, 1), 1)
  assert.equal(stepEpisode(2, 3, 1), null)
  assert.equal(stepEpisode(0, 3, -1), null)
  assert.equal(stepEpisode(-1, 3, 1), null)
  assert.equal(stepEpisode(1, 3, 0), 1)
  assert.equal(canStep(1, 3, 1), true)
  assert.equal(canStep(2, 3, 1), false)
})

test('createPlaybackFlow 只回调合法下标', () => {
  const calls: number[] = []
  let active = 1
  const flow = createPlaybackFlow({
    episodeCount: () => 3,
    activeIndex: () => active,
    playAt: (index) => {
      calls.push(index)
      active = index
    },
  })
  assert.equal(flow.next(), true)
  assert.deepEqual(calls, [2])
  assert.equal(flow.next(), false)
  assert.equal(flow.prev(), true)
  assert.equal(flow.prev(), true)
  assert.equal(flow.prev(), false)
  assert.deepEqual(calls, [2, 1, 0])
})

test('ended：循环才重播，否则停住', () => {
  assert.deepEqual(decideAdvance({ ...base, status: 'ended', loop: true }), {
    action: 'replay',
    reason: 'ended',
    outroFired: false,
  })
  assert.deepEqual(decideAdvance({ ...base, status: 'ended', loop: false, outroFired: true }), {
    action: 'none',
    reason: 'ended',
    outroFired: true,
  })
})

test('非 playing 状态不检查片尾', () => {
  for (const status of ['idle', 'opening', 'paused', 'buffering', 'error']) {
    assert.deepEqual(
      decideAdvance({ ...base, status, position: 999, outroSec: 10, canGoNext: true }),
      { action: 'none', reason: 'none', outroFired: false },
    )
  }
})

test('未到片尾 / 未设置片尾不动作', () => {
  assert.deepEqual(decideAdvance({ ...base, position: 9.9, outroSec: 10 }), {
    action: 'none',
    reason: 'none',
    outroFired: false,
  })
  assert.deepEqual(decideAdvance({ ...base, position: 99, outroSec: null }), {
    action: 'none',
    reason: 'none',
    outroFired: false,
  })
})

test('片尾：循环重播并复位触发标记', () => {
  assert.deepEqual(
    decideAdvance({ ...base, position: 10, outroSec: 10, loop: true, canGoNext: true }),
    { action: 'replay', reason: 'outro', outroFired: false },
  )
})

test('片尾：有下一集则下一集并置位', () => {
  assert.deepEqual(
    decideAdvance({ ...base, position: 12, outroSec: 10, canGoNext: true }),
    { action: 'next', reason: 'outro', outroFired: true },
  )
})

test('片尾：最后一集停住但只触发一次', () => {
  const first = decideAdvance({ ...base, position: 12, outroSec: 10, canGoNext: false })
  assert.deepEqual(first, { action: 'none', reason: 'outro', outroFired: true })
  // 下一拍（5Hz）不应再次提示 / 动作
  assert.deepEqual(
    decideAdvance({ ...base, position: 12.2, outroSec: 10, canGoNext: false, outroFired: first.outroFired }),
    { action: 'none', reason: 'outro', outroFired: true },
  )
})

test('已触发过片尾后不再重复', () => {
  assert.deepEqual(
    decideAdvance({ ...base, position: 20, outroSec: 10, canGoNext: true, outroFired: true }),
    { action: 'none', reason: 'outro', outroFired: true },
  )
})

test('非法位置 / 片尾值不误触发', () => {
  assert.deepEqual(decideAdvance({ ...base, position: Number.NaN, outroSec: 10 }), {
    action: 'none',
    reason: 'none',
    outroFired: false,
  })
  assert.deepEqual(decideAdvance({ ...base, position: 20, outroSec: Number.NaN }), {
    action: 'none',
    reason: 'none',
    outroFired: false,
  })
})

test('resumedPosition 容错', () => {
  assert.equal(resumedPosition({ positionSec: 12.5 }, 3), 12.5)
  assert.equal(resumedPosition({ positionSec: Number.NaN }, 3), 3)
  assert.equal(resumedPosition({}, 4), 4)
  assert.equal(resumedPosition(null, 5), 5)
  assert.equal(resumedPosition({ positionSec: -2 }, 6), 0)
})
