const cache = new Map<string, HTMLImageElement>()
window.addEventListener('cw-chat-logout', () => cache.clear())

export function cachedAvatar(user: string) {
  const image = cache.get(user)
  if (image && !image.isConnected) return image
}

export async function decodeAvatar(url: string) {
  const image = new Image()
  image.alt = ''
  image.referrerPolicy = 'no-referrer'
  image.src = url
  await image.decode()
  return image
}

export function rememberAvatar(user: string, image: HTMLImageElement) {
  cache.delete(user)
  cache.set(user, image)
  if (cache.size > 100) cache.delete(cache.keys().next().value!)
}
