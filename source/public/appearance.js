(() => {
  const root = document.documentElement
  const keys = ['background','surface','sidebar','border','text','muted','accent','tile-focus']
  const derived = ['highlight-surface','mention-surface','accent-text','danger','success']
  const rgb = value => [1,3,5].map(index => parseInt(value.slice(index,index+2),16))
  const mix = (a,b,weight) => '#' + rgb(a).map((v,i) => Math.round(v*(1-weight)+rgb(b)[i]*weight).toString(16).padStart(2,'0')).join('')
  const luminance = color => rgb(color).reduce((sum,byte,i) => {
    const v = byte / 255
    return sum + [0.2126,0.7152,0.0722][i] * (v <= 0.04045 ? v/12.92 : ((v+0.055)/1.055)**2.4)
  },0)
  const ink = color => luminance(color) > 0.179 ? '#000000' : '#ffffff'
  function readable(value, surfaces, minimum) {
    const levels = surfaces.map(luminance)
    const target = ink(surfaces[0])
    for (let step=0; step<=40; step++) {
      const option = mix(value,target,step/40)
      const level = luminance(option)
      if (levels.every(other => (Math.max(level,other)+0.05)/(Math.min(level,other)+0.05) >= minimum)) return option
    }
    return target
  }

  const highlights = {gold:'#bf8cff',slate:'#c7b8ff',fern:'#d3c3ff',paper:'#765396',cloud:'#69488e',mist:'#64468e'}
  const focus = {gold:'#a5bec7',slate:'#a2becf',fern:'#a9c9bf',paper:'#415969',cloud:'#405a68',mist:'#385769'}
  const chatKeys = ['highlight-border','mention-accent']
  const chatOverrides = ['highlight-border','mention-accent','highlight-surface','mention-surface']
  const defaults = ['default-highlight-border','default-mention-accent']
  const hex = value => /^#[0-9a-f]{6}$/i.test(value)
  window.applyPalette = (system,chat) => {
    for (const key of [...keys,...chatKeys,...derived,...defaults]) root.style.removeProperty('--'+key)
    for (const key of chatOverrides) root.style.removeProperty('--chat-'+key)
    const custom = system && keys.every(key => hex(system[key]))
    delete root.dataset.custom
    if (!custom && !chat) return
    const style = custom ? null : getComputedStyle(root)
    const colors = custom ? system : Object.fromEntries(keys.map(key => [key,style.getPropertyValue('--'+key).trim()]))
    if (!keys.every(key => hex(colors[key]))) return
    const highlight = highlights[root.dataset.theme] ?? highlights.gold
    const mention = custom ? focus[root.dataset.theme] ?? focus.gold : colors['tile-focus']
    const accents = {
      'highlight-border':hex(chat?.['highlight-border']) ? chat['highlight-border'] : highlight,
      'mention-accent':hex(chat?.['mention-accent']) ? chat['mention-accent'] : mention,
    }
    const palette = {...colors}
    const background = palette.background
    const dark = ink(background) === '#ffffff'
    if (custom) root.dataset.custom = dark ? 'dark' : 'light'
    for (const key of ['surface','sidebar']) {
      for (let step=0; step<=20; step++) {
        palette[key] = mix(colors[key],background,step/20)
        if (ink(palette[key]) === ink(background)) break
      }
    }
    const surfaces = [background,palette.surface,palette.sidebar]
    for (const key of ['border','tile-focus']) palette[key] = readable(colors[key],surfaces,3)
    function tint(color,weight) {
      while (weight > 0) {
        const result = mix(background,color,weight)
        if (ink(result) === ink(background)) return result
        weight -= 0.01
      }
      return background
    }
    palette['mention-surface'] = tint(mention,0.12)
    palette['highlight-surface'] = tint(highlight,0.15)
    const defaultSurfaces = [...surfaces,palette['mention-surface'],palette['highlight-surface']]
    palette['mention-accent'] = readable(mention,defaultSurfaces,4.5)
    palette['highlight-border'] = readable(highlight,defaultSurfaces,4.5)
    for (const key of ['text','muted','accent']) palette[key] = readable(colors[key],defaultSurfaces,4.5)
    palette['accent-text'] = ink(palette.accent)
    palette.danger = readable(dark ? '#ff9baf' : '#8d3846',surfaces,4.5)
    palette.success = readable(dark ? '#98e3c2' : '#3d5846',surfaces,4.5)
    if (custom) {
      for (const key of [...keys,...chatKeys,...derived]) root.style.setProperty('--'+key,palette[key])
      root.style.setProperty('--default-highlight-border',highlight)
      root.style.setProperty('--default-mention-accent',mention)
    }
    if (chat) {
      const changed = [
        accents['highlight-border'].toLowerCase() !== highlight,
        accents['mention-accent'].toLowerCase() !== mention.toLowerCase(),
      ]
      if (custom && changed.some(Boolean)) changed.fill(true)
      const chatSurfaces = [...surfaces]
      for (const [index,key] of ['highlight-surface','mention-surface'].entries()) {
        const color = changed[index]
          ? tint(accents[chatKeys[index]],index === 0 ? 0.15 : 0.12)
          : custom ? palette[key] : style.getPropertyValue('--'+key).trim()
        chatSurfaces.push(color)
        if (changed[index]) root.style.setProperty('--chat-'+key,color)
      }
      for (const [index,key] of chatKeys.entries()) {
        if (changed[index]) root.style.setProperty('--chat-'+key,readable(accents[key],chatSurfaces,4.5))
      }
    }
  }

  if (root.dataset.appearance) {
    const bytes = Uint8Array.from(atob(root.dataset.appearance), c => c.charCodeAt(0))
    const saved = JSON.parse(new TextDecoder().decode(bytes))
    window.initialAppearance = saved
    window.applyPalette(saved.slots[saved.selected]?.colors,saved.chat?.slots[saved.chat.selected]?.colors)
    delete root.dataset.appearance
  }
})()
