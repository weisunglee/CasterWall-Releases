(() => {
  const report = typeof reportPlayback === 'function' ? reportPlayback : undefined
  const { adapter, source, script, failure } = JSON.parse(document.querySelector('main').dataset.player)
  const frame = document.querySelector('iframe')
  const origin = new URL(source).origin
  let player
  let desired = true
  let authorized = false
  let ready = false
  let failed = false
  let owned = false
  let preserve = false
  let waiting = ''
  let timer
  let deadline
  let initial = true

  let previous
  let interactive = false
  let observedAt = 0
  let lastLevel
  let candidate
  let sampling = 0
  let retryAt = 0
  let confirmed = false
  let pendingLevel = 0
  let pendingUntil = 0
  let held = false
  let restoring = false
  let reinforcing = false
  let followUp
  let phase = 'idle'
  let startTimer
  let positionTimer
  let duration
  let live = false
  if (adapter.autoplay) {
    Object.defineProperty(window, 'wallPlay', {value: () => {
      if (phase !== 'offered' || failed) return
      phase = 'requested'
      sync()
      if (phase === 'requested') releasePlayback('blocked')
    }})
  }

  function playbackReady(muted, volume) {
    if (!adapter.autoplay || failed || frame.inert || (desired && (!muted || (adapter.gain && volume)))) return
    if (phase === 'idle') {
      phase = 'offered'
      report?.('ready')
    } else if (phase === 'requested') {
      phase = 'starting'
      startTimer = setTimeout(() => releasePlayback('blocked'), 15000)
      try { player.playVideo() } catch { releasePlayback('blocked') }
    }
  }

  function releasePlayback(state) {
    if (!adapter.autoplay || (state !== 'ended' && (phase === 'idle' || phase === 'stopped'))) return
    clearTimeout(startTimer)
    clearTimeout(positionTimer)
    positionTimer = undefined
    phase = 'stopped'
    report?.(state)
  }

  function samplePosition() {
    if (live || phase !== 'playing') return
    try {
      const length = player.getDuration()
      if (player.getVideoData?.()?.isLive || (duration !== undefined && length > duration + 1)) {
        live = true
        report?.('live')
        return
      }
      if (Number.isFinite(length) && length > 0) {
        if (length === duration) {
          const seconds = Math.floor(player.getCurrentTime())
          if (seconds >= 0 && seconds <= 2147483647) report?.('at:' + seconds)
        }
        duration = length
      }
    } catch {}
    positionTimer = setTimeout(samplePosition, 1000)
  }

  function reinforce() {
    clearTimeout(followUp)
    if (failed || !ready || !desired || reinforcing) return
    if (!waiting) {
      reinforcing = true
      try {
        if (adapter.gain) {
          if (held) quiet()
        } else if (player[adapter.muted]() === true) player[adapter.mute]()
      } catch { return fail() }
      finally { reinforcing = false }
    }
    sync()
  }
  let releaseAt = 0
  let settleBy = 0
  let uncertain
  function unavailable() {
    if (failed) return
    if (adapter.gain) {
      previous = 0
      pendingLevel = 0
      candidate = 0
      lastLevel = undefined
      restoring = false
    }
    if (desired && interactive && adapter.gain && ready && !waiting) {
      held = true
      waiting = 'mute'
      deadline = performance.now() + 2500
      quiet()
    }
    if (authorized && !desired) {
      interactive = true
      if (ready && adapter.gain) timer = setTimeout(sync, 500)
      frame.inert = false
      return
    }
    if (uncertain === undefined) uncertain = performance.now()
    frame.inert = true
    if (performance.now() - uncertain >= 2500) return fail()
    timer = setTimeout(sync, 40)
  }
  function fail(state = 'blocked') {
    releasePlayback(state)
    failed = true
    clearTimeout(followUp)
    clearTimeout(timer)
    frame.remove()
    document.querySelector('main').textContent = failure
  }
  function quiet() {
    retryAt = performance.now() + 250
    const active = reinforcing
    reinforcing = true
    try {
      player[adapter.mute]()
      player[adapter.gain](0)
      player[adapter.mute]()
    } finally {
      reinforcing = active
    }
  }
  function levelSync(muted, volume) {
    const now = performance.now()
    if (desired) {
      const entering = !held
      if (entering) {
        if (!interactive && !sampling) {
          candidate = muted ? 0 : volume
          sampling = now + 300
        }
        if (sampling && now < sampling) {
          timer = setTimeout(sync, sampling - now)
          return
        }
        const stable = volume === candidate || (volume === lastLevel && now - observedAt >= 100)
        previous = !muted && stable ? volume : 0
        confirmed = false
        sampling = 0
        held = true
        waiting = ''
      }
      if (!confirmed && volume > 0) {
        if (volume !== previous) previous = 0
        if (volume !== pendingLevel) pendingLevel = 0
        if (!muted && pendingLevel && now < pendingUntil) previous = pendingLevel
      }
      if (!waiting && (entering || !muted || volume)) {
        waiting = 'mute'
        frame.inert = true
        deadline = now + 2500
        quiet()
      } else if (waiting && (!muted || volume)) {
        if (now >= deadline) return fail()
        if (now >= retryAt) quiet()
      } else {
        confirmed = true
        pendingLevel = 0
        waiting = ''
        interactive = true
        frame.inert = false
      }
      timer = setTimeout(sync, waiting ? 20 : 50)
      return
    }
    sampling = 0
    if (held && waiting && previous && now < Math.min(deadline, settleBy)) {
      if (!muted || volume) {
        timer = setTimeout(sync, 40)
        return
      }
      waiting = ''
    }
    if (held && previous && muted && now < releaseAt) {
      timer = setTimeout(sync, releaseAt - now)
      return
    }
    if (held && previous && muted && volume === 0 && !waiting) {
      restoring = true
      deadline = now + 2500
      frame.inert = true
      player[adapter.gain](previous)
    }
    held = false
    waiting = ''
    if (restoring && !volume && muted && now < deadline) {
      timer = setTimeout(sync, 40)
      return
    }
    const restore = restoring && muted && volume === previous && volume > 0
    if (restore) {
      pendingLevel = volume
      pendingUntil = now + 2500
      player[adapter.unmute]()
    } else if (!muted || volume !== pendingLevel || now >= pendingUntil) pendingLevel = 0
    restoring = false
    previous = 0
    const level = restore || !muted ? volume : 0
    if (!level || restore || level === lastLevel) candidate = level
    observedAt = now
    lastLevel = level
    interactive = true
    frame.inert = false
    timer = setTimeout(sync, 500)
  }
  function sync() {
    if (failed || !authorized) return
    clearTimeout(timer)
    if (!ready) {
      if (!desired) {
        interactive = true
        frame.inert = false
      }
      else if (!frame.inert || uncertain !== undefined) unavailable()
      return
    }
    try {
      const muted = player[adapter.muted]()
      const volume = player[adapter.volume]()
      if (typeof muted !== 'boolean' || !Number.isFinite(volume) || volume < 0 || volume > 100) return unavailable()
      const recovered = uncertain !== undefined
      uncertain = undefined
      if (recovered && desired && adapter.gain && waiting === 'mute' && volume > 0 && performance.now() < deadline) quiet()
      if (adapter.gain) {
        levelSync(muted, volume)
        playbackReady(muted, volume)
        return
      }
      if (desired && !interactive && frame.inert && !waiting && !muted && volume && !sampling) {
        sampling = performance.now() + 100
      }
      if (desired && sampling > performance.now()) {
        timer = setTimeout(sync, sampling - performance.now())
        return
      }
      sampling = 0
      if (desired && muted && !owned && !waiting) preserve = true
      if (!volume && (desired || waiting === 'mute')) preserve = true
      if (preserve) owned = false
      if (waiting && muted === (waiting === 'mute')) waiting = ''
      if (waiting && performance.now() > deadline) {
        if (desired) return fail()
        waiting = ''
        owned = false
      }
      if (!waiting) {
        if (desired && !muted) {
          owned = !preserve && volume > 0
          waiting = 'mute'
        } else if (!desired && owned && muted && volume > 0) {
          if (performance.now() < releaseAt) {
            timer = setTimeout(sync, releaseAt - performance.now())
            return
          }
          owned = false
          waiting = 'unmute'
        } else {
          if (!desired || !volume) owned = false
          interactive = true
          frame.inert = false
        }
        if (waiting) {
          deadline = performance.now() + 2500
          frame.inert = true
          player[adapter[waiting]]()
        }
      }
      playbackReady(muted, volume)
      if (waiting || desired) timer = setTimeout(sync, waiting ? 20 : 50)
    } catch {
      fail()
    }
  }

  addEventListener('message', event => {
    if (event.source !== frame.contentWindow || event.origin !== origin) event.stopImmediatePropagation()
  }, true)
  Object.defineProperty(window, 'wallMute', {value: value => {
    if (typeof value !== 'boolean' || failed) return
    authorized = true
    if (!desired && value) {
      preserve = false
      if (restoring || (adapter.gain && held && waiting)) {
        restoring = false
        held = true
        waiting = 'mute'
        deadline = performance.now() + 2500
        try { quiet() } catch { return fail() }
      }
    }
    if (desired && !value) {
      releaseAt = performance.now() + 90
      settleBy = performance.now() + 1000
    }
    if (value && waiting === 'unmute') {
      waiting = ''
      owned = true
      try { player[adapter.mute]() } catch { return fail() }
    }
    if (!value) clearTimeout(followUp)
    desired = value
    sync()
  }})
  window[adapter.callback] = () => {
    if (failed || !initial) return
    initial = false
    try {
      player = new window[adapter.namespace][adapter.player](frame, {events: {
        ...(adapter.state ? {[adapter.state](event) {
          if (failed || !ready || event.target !== player) return
          if (adapter.autoplay) {
            if (event.data === 3 && phase === 'starting') {
              clearTimeout(startTimer)
            } else if (event.data === 1 || event.data === 3) {
              clearTimeout(startTimer)
              phase = 'playing'
              report?.('playing')
              if (event.data === 1 && positionTimer === undefined) samplePosition()
            } else if (event.data === 0) {
              releasePlayback('ended')
            } else if ((event.data === 2 && phase === 'starting') ||
                       ([-1, 2].includes(event.data) && phase === 'playing')) {
              releasePlayback(event.data === 2 && document.hidden ? 'hidden' : 'stopped')
            }
          }
          if (!desired || reinforcing) return
          reinforce()
          if (!failed && desired) followUp = setTimeout(reinforce, 250)
        }} : {}),
        ...(adapter.autoplay ? {[adapter.autoplay.blocked]: () => releasePlayback('blocked')} : {}),
        [adapter.ready](event) {
          if (failed || ready || event.target !== player) return
          ready = true
          sync()
        },
        [adapter.error]() {
          releasePlayback('blocked')
          if (!failed) document.querySelector('main').setAttribute('aria-label', failure)
        }
      }})
    } catch {
      fail()
    }
  }
  addEventListener('pagehide', () => fail('hidden'))
  frame.src = source
  const sdk = document.createElement('script')
  sdk.onerror = () => { if (!failed) document.querySelector('main').setAttribute('aria-label', failure) }
  sdk.src = script
  document.head.append(sdk)
})()
