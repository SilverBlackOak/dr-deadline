import { expect, mock, test } from 'claude-code/testing'

const SECRET_WORDS = 'my private prompt'
type Sent = { url: string; body: { state: string; session: string; at: number }; raw: string; init: any }

const setup = (on: any, how: 'up' | 'closed' | 'refuses' | 'hangs' = 'up') => {
  const sent: Sent[] = []
  const clock = mock.clock(on, { now: 1000 })
  mock.env(on, { USERPROFILE: 'C:\\Users\\me' })
  on('session.id', () => ({ value: 'session-1' }))
  on('fs.read', (_: any, e: any) => {
    expect(e.path).toBe('C:\\Users\\me\\.ai-punisher\\signal.json')
    if (how === 'closed') throw new Error('ENOENT')
    return { value: JSON.stringify({ port: 5000, secret: 's3' }) }
  })
  on('http.fetch', async (_: any, e: any) => {
    sent.push({ url: e.url, raw: e.init.body, body: JSON.parse(e.init.body), init: e.init })
    if (how === 'refuses') throw new Error('ECONNREFUSED')
    if (how === 'hangs') await clock.sleep(900)
    return { value: { status: 204, ok: true, headers: {}, text: '' } }
  })
  on('turn.start', (_: any, e: any) => ({ turnId: e.turnId }))
  on('turn.complete', (_: any, e: any) => ({ text: e.answer }))
  on('session.state', (_: any, e: any) => ({ status: e.status }))
  on('session.end', (_: any, e: any) => ({ sessionId: e.sessionId }))
  return { sent, clock, states: () => sent.map(s => s.body.state) }
}
const start = ($: any, more = {}) => $.turn.start({ text: SECRET_WORDS, turnId: 't1', ...more })
const complete = ($: any, reason = 'answer', more = {}) =>
  $.turn.complete({ answer: SECRET_WORDS, durationMs: 5, isAborted: reason === 'aborted', turnId: 't1', reason, ...more })

test('start and finish send only a state, an id and a time', async ($, on) => {
  const { sent, clock, states } = setup(on)
  expect(await start($)).toEqual({ turnId: 't1' })
  await clock.settle()
  expect(await complete($)).toEqual({ text: SECRET_WORDS })
  await clock.settle()
  expect(states()).toEqual(['started', 'finished'])
  for (const s of sent) {
    expect(Object.keys(s.body).sort()).toEqual(['at', 'session', 'state'])
    expect(s.body.session).toBe('session-1')
    expect(s.raw.includes('private')).toBe(false)
    expect(s.url).toBe('http://127.0.0.1:5000/signal')
    expect(s.init.timeoutMs < 1000).toBe(true)
  }
})

test('an interrupt and an error are told apart', async ($, on) => {
  const { clock, states } = setup(on)
  await start($); await complete($, 'aborted'); await start($); await complete($, 'error')
  await clock.settle()
  expect(states()).toEqual(['started', 'interrupted', 'started', 'failed'])
})

test('a permission wait pauses and resumes', async ($, on) => {
  const { clock, states } = setup(on)
  await start($)
  await $.session.state({ status: 'busy' })
  await $.session.state({ status: 'waiting', waitingFor: 'permission prompt' })
  await clock.settle()
  await clock.advance(15_000)
  await $.session.state({ status: 'busy' })
  await clock.settle()
  expect(states()).toEqual(['started', 'waiting', 'waiting', 'resumed'])
})

test('busy just before the turn start sends one start', async ($, on) => {
  const { clock, states } = setup(on)
  await $.session.state({ status: 'busy' }); await start($); await complete($); await start($)
  await clock.settle()
  expect(states()).toEqual(['started', 'finished', 'started'])
})

test('subagent turns are ignored', async ($, on) => {
  const { clock, states } = setup(on)
  await start($, { agentId: 'a1' }); await complete($, 'answer', { agentId: 'a1' })
  await clock.settle()
  expect(states()).toEqual([])
})

test('it repeats while working and stops afterwards', async ($, on) => {
  const { clock, states } = setup(on)
  await start($); await clock.settle()
  await clock.advance(15_000); await clock.advance(15_000)
  await complete($); await clock.settle(); await clock.advance(60_000)
  expect(states()).toEqual(['started', 'working', 'working', 'finished'])
})

test('a turn that ends without its end event is closed by idle', async ($, on) => {
  const { clock, states } = setup(on)
  await start($); await $.session.state({ status: 'idle' }); await clock.settle(); await clock.advance(3_000)
  expect(states()).toEqual(['started', 'finished'])
})

test('a late idle does not close the next turn', async ($, on) => {
  const { clock, states } = setup(on)
  await start($); await $.session.state({ status: 'idle' }); await complete($); await start($)
  await clock.settle(); await clock.advance(3_000)
  expect(states()).toEqual(['started', 'finished', 'started'])
})

test('with the pet closed nothing is sent and Claude goes on', async ($, on) => {
  const { clock, states } = setup(on, 'closed')
  expect(await start($)).toEqual({ turnId: 't1' })
  expect(await complete($)).toEqual({ text: SECRET_WORDS })
  await clock.settle()
  expect(states()).toEqual([])
})

for (const how of ['refuses', 'hangs'] as const) {
  test(`a pet that ${how} never delays a turn`, async ($, on) => {
    setup(on, how)
    expect(await start($)).toEqual({ turnId: 't1' }) // the clock never moves, so waiting for the send would hang here
    expect(await complete($)).toEqual({ text: SECRET_WORDS })
  })
}

test('session end is sent with the ending id', async ($, on) => {
  const { sent } = setup(on)
  await $.session.end({ reason: 'clear', sessionId: 'old', resume: { id: 'old' } } as any)
  expect(sent[0]?.body.state).toBe('ended')
  expect(sent[0]?.body.session).toBe('old')
})