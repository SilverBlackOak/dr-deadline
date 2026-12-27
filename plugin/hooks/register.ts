// Observes when Claude works and tells the desktop pet. It sends a state, the session id and a time, nothing else.
// Every hook returns next(e) untouched and never waits for a send, so Claude is not delayed or changed.
import type { EngineInterface, Register } from 'claude-code'

type State = 'started' | 'working' | 'waiting' | 'resumed' | 'finished' | 'failed' | 'interrupted' | 'ended'

const BEAT_MS = 15_000
const SEND_MS = 900

let active = false // a main-conversation turn is running
let waiting = false // ... and it waits for the person
let early = false // "busy" came before this turn's own start event, so the start is already sent
let last: Promise<void> = Promise.resolve()
let beat: { cancel: () => void } | undefined

const post = async ($: EngineInterface, state: State, session: string, at: number) => {
  try {
    const home = await $.env.get('USERPROFILE')
    if (!home) return
    // The file exists only while the pet runs.
    const { port, secret } = JSON.parse(await $.fs.read(`${home}\\.ai-punisher\\signal.json`))
    if (!Number.isInteger(port) || typeof secret !== 'string') return
    await $.http.fetch(`http://127.0.0.1:${port}/signal`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-punisher-key': secret },
      body: JSON.stringify({ state, session, at }),
      timeoutMs: SEND_MS,
      redirect: 'manual',
    })
  } catch {
    // The pet is closed or busy. Claude must never notice.
  }
}

/** Sends in order, one at a time. The id and time are taken now, not when the send's turn comes. */
const send = ($: EngineInterface, state: State, id?: string): Promise<void> => {
  const facts = Promise.all([id ?? $.session.id(), $.clock.now()])
  last = Promise.all([facts, last]).then(([[session, at]]) => post($, state, session, at)).catch(() => {})
  return last
}

const begin = ($: EngineInterface) => {
  active = true
  waiting = false
  beat?.cancel()
  beat = $.clock.every(BEAT_MS, () => {
    if (active) void send($, waiting ? 'waiting' : 'working')
  })
  void send($, 'started')
}
const end = ($: EngineInterface, state: State, id?: string) => {
  active = false
  waiting = false
  early = false
  beat?.cancel()
  beat = undefined
  return send($, state, id)
}

export const register: Register = on => {
  on('turn.start', ($, e, next) => {
    if (e.agentId === undefined && !early) begin($)
    if (e.agentId === undefined) early = false
    return next(e)
  })

  on('turn.complete', ($, e, next) => {
    if (e.agentId === undefined) {
      void end($, e.reason === 'aborted' ? 'interrupted' : e.reason === 'answer' ? 'finished' : 'failed')
    }
    return next(e)
  })

  on('session.state', ($, e, next) => {
    if (e.status === 'waiting' && active && !waiting) {
      waiting = true
      void send($, 'waiting')
    } else if (e.status === 'busy' && waiting) {
      waiting = false
      void send($, 'resumed')
    } else if (e.status === 'busy' && !active) {
      begin($) // just before turn.start, or the plugin was loaded in the middle of a turn
      early = true
    } else if (e.status === 'idle' && active) {
      // turn.complete normally says this first; this covers a turn that ended without one.
      const turn = beat
      $.clock.after(3_000, () => {
        if (active && beat === turn) void end($, 'finished')
      })
    }
    return next(e)
  })

  on('session.end', async ($, e, next) => {
    await end($, 'ended', e.sessionId) // the one send that is waited for: the process is about to go
    return next(e)
  })
}