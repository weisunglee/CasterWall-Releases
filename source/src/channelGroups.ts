import type { Channel } from './channels'

export type Member = Pick<Channel, 'broadcaster_id' | 'login' | 'name'>
export interface ChannelGroup {
  id: string
  name: string
  collapsed: boolean
  members: Member[]
}

export type DragItem = {name:string; avatar?:string} & (
  | {type:'group'; id:string}
  | {type:'channel'; channel:Member; from?:string}
  | {type:'tile'; login:string; source:number}
)
export interface GroupTarget { id:string; member?:string; sort?:{ from:number; to:number; height:number; delta:number } }

export function reorder<T>(items:T[], from:number, to:number) {
  if (from < 0 || to < 0 || from === to) return
  items.splice(to,0,...items.splice(from,1))
}

export function dropInto(groups:ChannelGroup[], target:GroupTarget, item:DragItem) {
  const index = groups.findIndex(group => group.id === target.id)
  if (index < 0 || item.type === 'tile') return
  if (item.type === 'group') return reorder(groups, groups.findIndex(group => group.id === item.id), index)
  const members = groups[index].members
  const {broadcaster_id, login, name} = item.channel
  const existing = members.findIndex(member => member.broadcaster_id === broadcaster_id)
  const destination = members.findIndex(member => member.broadcaster_id === target.member)
  if (item.from === target.id) return reorder(members,existing,destination)
  if (existing >= 0) return
  if (item.from) {
    const source = groups.find(group => group.id === item.from)?.members
    const from = source?.findIndex(member => member.broadcaster_id === broadcaster_id)
    if (!source || from === undefined || from < 0) return
    source.splice(from,1)
  }
  members.splice(destination < 0 ? members.length : destination,0,{broadcaster_id,login,name})
}
