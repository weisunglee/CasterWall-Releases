const overlays = '#channels, .chat-pane:not([inert]), .quality-list, .source-tip, .badge-tip, .swap-busy, dialog[open], [popover], .tile-menu, .raid-invitations, .wall-toast, .whisper-toast, .master-panel, .player-unmute, #notifications, #whispers, .app-notice-stack:has(.app-notice), .app-notice:not(.app-notice-stack *), .shortcut-hint.visible, .drag-ghost, .slot-drop-label, .channel-drop-label'
type Box = Pick<DOMRect,'left'|'top'|'right'|'bottom'>
const size = (r:Box) => (r.right-r.left)*(r.bottom-r.top)

export function availableArea(rect:DOMRect, width:number, height:number) {
  let areas:Box[] = [{left:Math.ceil(rect.left),top:Math.ceil(rect.top),right:Math.floor(rect.right),bottom:Math.floor(rect.bottom)}]
  for (const node of Array.from(document.querySelectorAll(overlays))) {
    if (node.id === 'channels' && document.querySelector('.tile.zoom .frame-surface')) continue
    const box = node.getBoundingClientRect()
    if (!box.width || !box.height || getComputedStyle(node).visibility !== 'visible') continue
    const next:Box[] = []
    for (const r of areas) {
      if (box.left >= r.right || box.right <= r.left || box.top >= r.bottom || box.bottom <= r.top) {
        next.push(r)
        continue
      }
      for (const part of [{...r,right:Math.floor(box.left)}, {...r,left:Math.ceil(box.right)},
        {...r,bottom:Math.floor(box.top)}, {...r,top:Math.ceil(box.bottom)}]) {
        if (part.right-part.left >= width && part.bottom-part.top >= height) next.push(part)
      }
    }
    areas = next.sort((a,b)=>size(b)-size(a)).slice(0,64)
    if (!areas.length) return null
  }
  const {left:x,top:y,right,bottom} = areas[0]
  return {x,y,width:right-x,height:bottom-y}
}

export function observeOverlays(update:()=>void) {
  let pending = 0
  function schedule() {
    if (!pending) pending = requestAnimationFrame(()=>{pending = 0; update()})
  }
  const observer = new MutationObserver(records=>{
    for (const record of records) {
      if (record.type==='attributes') {
        if ((record.target as Element).matches(overlays+', dialog, .shortcut-hint, [popover], .workspace, .chat-pane, .app-notice-stack')) return schedule()
      } else {
        for (const node of [...Array.from(record.addedNodes),...Array.from(record.removedNodes)]) {
          if (node instanceof Element && (node.matches(overlays+', dialog, [popover], .app-notice') || node.querySelector(overlays))) return schedule()
        }
      }
    }
  })
  observer.observe(document.body,{subtree:true,childList:true,attributes:true,attributeFilter:['class','style','open','hidden','inert']})
  return ()=>{observer.disconnect(); cancelAnimationFrame(pending)}
}
