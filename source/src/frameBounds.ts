const overlays = '#channels, .chat-pane:not([inert]), .quality-list, .source-tip, .badge-tip, .swap-busy, dialog[open], [popover], .tile-menu, .raid-invitations, .wall-toast, .whisper-toast, .master-panel, .player-unmute, #notifications, #whispers, .app-notice-stack:has(.app-notice), .app-notice:not(.app-notice-stack *), .shortcut-hint.visible, .drag-ghost, .slot-drop-label, .channel-drop-label'
type Box = Pick<DOMRect,'left'|'top'|'right'|'bottom'>
const size = (r:Box) => (r.right-r.left)*(r.bottom-r.top)

function overlayBounds(ignored?:Element) {
  const zoomed = document.querySelector('.tile.zoom .frame-surface')
  return Array.from(document.querySelectorAll(overlays)).flatMap(node=>{
    if (ignored?.contains(node) || (zoomed && node.id === 'channels')) return []
    const box = node.getBoundingClientRect()
    return box.width && box.height && getComputedStyle(node).visibility === 'visible' ? [box] : []
  })
}

const eventBounds = new WeakMap<Event,Box[]>()

export function frameArea(rect:DOMRect, width:number, height:number, event?:Event|unknown[]) {
  if (!(event instanceof Event)) return availableArea(rect,width,height,overlayBounds())
  let boxes = eventBounds.get(event)
  if (!boxes) {
    boxes = overlayBounds()
    eventBounds.set(event,boxes)
  }
  return availableArea(rect,width,height,boxes)
}

function availableArea(rect:DOMRect, width:number, height:number, boxes:Box[]) {
  let areas:Box[] = [{left:Math.ceil(rect.left),top:Math.ceil(rect.top),right:Math.floor(rect.right),bottom:Math.floor(rect.bottom)}]
  for (const box of boxes) {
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

const handledEvents = new WeakSet<Event>()
let noticesPlaced = false

export function placeFrameNotices(event?:Event|unknown[]) {
  if (event instanceof Event) {
    if (handledEvents.has(event)) return
    handledEvents.add(event)
  }
  if (noticesPlaced) return
  noticesPlaced = true
  queueMicrotask(()=>{noticesPlaced = false})

  const notices = Array.from(document.querySelectorAll<HTMLElement>('.app-notice-stack:has(.app-notice), .workspace .wall-toast'))
  if (!notices.length) return
  const channelList = document.querySelector('.workspace.expanded > #channels')
  const sidebar = channelList?.getBoundingClientRect()
  const footer = channelList?.querySelector('.sidebar-footer')?.getBoundingClientRect()
  for (const notice of notices) notice.removeAttribute('data-frame-notice')
  if (!sidebar || !footer || sidebar.width < 200 || sidebar.right > innerWidth) return
  const surfaces = Array.from(document.querySelectorAll<HTMLElement>('.frame-surface'))
  const menu = channelList?.querySelector('#sidebar-actions')?.getBoundingClientRect()
  const footerTop = menu?.height ? Math.min(footer.top,menu.top) : footer.top
  let bottom = Math.ceil(innerHeight - footerTop) + 8
  for (const notice of notices) {
    const original = notice.getBoundingClientRect()
    if (!original.width || !original.height) continue
    let boxes:Box[]|undefined
    let withoutNotice:Box[]|undefined
    const blocksPlayer = surfaces.some(surface => {
      const width = Number(surface.dataset.frameWidth), height = Number(surface.dataset.frameHeight)
      const rect = surface.getBoundingClientRect()
      if (original.left >= rect.right || original.right <= rect.left ||
          original.top >= rect.bottom || original.bottom <= rect.top ||
          Math.floor(rect.right) - Math.ceil(rect.left) < width ||
          Math.floor(rect.bottom) - Math.ceil(rect.top) < height) return false
      return !availableArea(rect,width,height,boxes ??= overlayBounds()) &&
        !!availableArea(rect,width,height,withoutNotice ??= overlayBounds(notice))
    })
    if (!blocksPlayer) continue
    const width = Math.floor(sidebar.width) - 16 + 'px'
    const offset = bottom + 'px'
    if (notice.style.getPropertyValue('--frame-notice-width') !== width) notice.style.setProperty('--frame-notice-width',width)
    if (notice.style.getPropertyValue('--frame-notice-bottom') !== offset) notice.style.setProperty('--frame-notice-bottom',offset)
    notice.setAttribute('data-frame-notice','')
    const box = notice.getBoundingClientRect()
    if (box.left < sidebar.left || box.right > sidebar.right || box.top < sidebar.top ||
        box.bottom > Math.min(sidebar.bottom,innerHeight) ||
        notice.scrollWidth > notice.clientWidth || notice.scrollHeight > notice.clientHeight) {
      notice.removeAttribute('data-frame-notice')
    } else bottom = Math.ceil(innerHeight - box.top) + 8
  }
}

const pendingUpdates = new Set<()=>void>()
let updateFrame = 0

function scheduleFrameUpdate(update:()=>void) {
  pendingUpdates.add(update)
  if (updateFrame) return
  updateFrame = requestAnimationFrame(()=>{
    updateFrame = 0
    const updates = [...pendingUpdates]
    pendingUpdates.clear()
    if (!updates.length) return
    for (const callback of updates) callback()
  })
}

export function observeOverlays(update:()=>void) {
  function schedule() {
    scheduleFrameUpdate(update)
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
  return ()=>{observer.disconnect(); pendingUpdates.delete(update)}
}
