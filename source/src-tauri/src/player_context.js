(() => {
  if (self === top || parent !== top || location.origin !== 'https://player.twitch.tv') return
  const host = document.referrer && new URL(document.referrer).origin
  if (host !== __VIEWER_ORIGIN__) return
  const login = new URL(location.href).searchParams.get('channel')
  const manual = new WeakMap()
  const previous = new WeakMap()
  const levels = new WeakMap()
  let gain = 1
  let master = new URL(location.href).searchParams.get('muted') === 'true'
  let startupMute = master
  let focusMute
  let patrol = false
  function baseVolume(media) {
    const level = levels.get(media)
    return level && level.output === media.volume ? level.base : media.volume
  }
  function applyAudio(media, base = baseVolume(media)) {
    if (patrol && !manual.has(media)) {
      manual.set(media, {paused:media.paused, volume:baseVolume(media), muted:previous.get(media) ?? media.muted})
    }
    const output = base * gain
    if (media.volume !== output) media.volume = output
    levels.set(media, {base, output:media.volume})
    if (master || focusMute !== undefined) {
      if (!previous.has(media)) previous.set(media, startupMute ? false : media.muted)
      const muted = master || focusMute === true
      if (media.muted !== muted) media.muted = muted
    } else if (startupMute || previous.has(media)) {
      media.muted = previous.get(media) ?? false
      previous.delete(media)
      startupMute = false
    }
  }
  addEventListener('message', event => {
    if (event.source !== parent || event.origin !== host || event.data?.login !== login) return
    if (event.data.type !== 'cw-master-mute' || typeof event.data.muted !== 'boolean') return
    const value = event.data.gain
    if (value !== undefined) {
      if (!Number.isFinite(value) || value <= 0 || value > 1) return
      gain = value
    }
    patrol = event.data.patrol === true
    master = event.data.muted
    focusMute = typeof event.data.focusMute === 'boolean' ? event.data.focusMute : undefined
    document.querySelectorAll('video,audio').forEach(media => {
      const state = !patrol && manual.get(media)
      if (state) {
        manual.delete(media)
        previous.set(media,state.muted)
        applyAudio(media,state.volume)
        if (state.paused) media.pause()
        else if (media.paused) void media.play().catch(() => {})
      } else applyAudio(media)
    })
  })
  for (const name of ['loadstart','play','playing','volumechange']) {
    addEventListener(name, event => {
      const media = event.target
      if (!(media instanceof HTMLMediaElement)) return
      applyAudio(media)
    }, true)
  }
  parent.postMessage({type:'cw-audio-ready',login},host)
  const videos = new Map()
  let failed = false
  function report() {
    parent.postMessage({ type: 'cw-playback', login, failed, active: videos.size > 0, playing: [...videos.values()].some(sample => sample.advanced) }, host)
  }
  for (const name of ['playing', 'pause', 'ended', 'waiting', 'seeking', 'emptied', 'error']) {
    addEventListener(name, event => {
      const video = event.target
      if (!event.isTrusted || !(video instanceof HTMLVideoElement)) return
      if (name === 'playing') {
        failed = false
        videos.set(video, { time: video.currentTime, advanced: false })
      } else {
        videos.delete(video)
        if (!videos.size && (name === 'ended' || name === 'error')) failed = true
      }
      report()
    }, true)
  }
  setInterval(() => {
    if (!videos.size) return
    for (const [video, sample] of videos) {
      if (!video.isConnected || video.paused || video.ended || video.error) videos.delete(video)
      else {
        sample.advanced = !video.seeking && video.readyState >= 3 && video.currentTime > sample.time
        sample.time = video.currentTime
      }
    }
    report()
  }, 2000)
  addEventListener('pagehide', () => { videos.clear(); report() })
  function drag(event) {
    if (!event.isTrusted || event.target.closest?.('input, textarea, select, [contenteditable]')) return
    event.preventDefault()
    const types = event.dataTransfer?.types
    if (event.type === 'drop' || !types ||
        !(types.includes('text/uri-list') || types.includes('text/plain') || types.includes('application/x-casterwall-slot'))) return
    parent.postMessage({type:'cw-player-drag', login, x:event.clientX, y:event.clientY}, host)
  }
  addEventListener('dragenter', drag, true)
  addEventListener('dragover', drag, true)
  addEventListener('drop', drag, true)
  let press
  let handledClick
  function moved(event) {
    if (press && Math.hypot(event.clientX - press.clientX, event.clientY - press.clientY) >= 6) press = undefined
  }
  function cancelSelection() {
    press = undefined
  }
  addEventListener('blur', cancelSelection)
  addEventListener('keydown', event => {
    cancelSelection()
    if (event.isTrusted && event.key === 'Escape' && handledClick && !document.fullscreenElement) {
      parent.postMessage({type:'cw-player-escape'},host)
    }
  }, true)
  addEventListener('pointerdown', event => {
    cancelSelection()
    const target = event.target
    if (!event.isTrusted || !event.isPrimary || event.button !== 0 || document.fullscreenElement ||
        !(target instanceof Element) || target.closest('button, a, input, select, textarea, label, [contenteditable], [role="button"], [role="slider"], [role="menu"]')) return
    if ((target instanceof HTMLVideoElement && !target.controls) || target.matches('[data-a-target="player-overlay-click-handler"]')) press = event
  }, true)
  addEventListener('pointermove', moved, true)
  addEventListener('pointercancel', () => { press = undefined }, true)
  addEventListener('click', event => {
    moved(event)
    handledClick = undefined
    const start = press
    press = undefined
    if (!start || !document.hasFocus() || !event.isTrusted || event.button !== 0 || event.detail < 1 || event.target !== start.target ||
        event.ctrlKey || event.metaKey || event.shiftKey || event.altKey || document.fullscreenElement) return
    event.preventDefault()
    event.stopImmediatePropagation()
    handledClick = event.target
    const {clientX:x, clientY:y, detail:count} = event
    parent.postMessage({type:'cw-player-select', login, x, y, count, clickedAt:performance.timeOrigin + event.timeStamp},host)
  }, true)
  addEventListener('dblclick', event => {
    if (!event.isTrusted || event.target !== handledClick || document.fullscreenElement) return
    handledClick = undefined
    event.preventDefault()
    event.stopImmediatePropagation()
  }, true)
  addEventListener('contextmenu', event => {
    if (!event.isTrusted || document.fullscreenElement) return
    event.preventDefault()
    parent.postMessage({ type: 'cw-player-context', x: event.clientX, y: event.clientY }, host)
  }, { capture: true })
})()
