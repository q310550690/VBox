/**
 * 图片地址处理。
 *
 * 豆瓣封面（img*.doubanio.com）直连需要 `Referer: https://movie.douban.com/`，
 * 在 WebView 里直接 <img src> 会返回 418。桌面端由 Rust 本机服务提供
 * `GET /img?url=<图片地址>` 代理并把前缀作为 `imageProxy` 返回；这里负责拼接。
 * 浏览器预览没有本机服务（imageProxy 为空），演示数据用可直接访问的图片地址。
 */
const IMAGE_MARKER_KEYS = ['referer=', 'user-agent=', 'cookie=', 'origin=', 'accept=']

/**
 * catvod 蜘蛛的封面 URL 约定：地址后用 `@` 拼接请求头，
 * 例如 `https://img3.doubanio.com/x.jpg@Referer=https://api.douban.com/@User-Agent=Mozilla/5.0…`。
 * 这里把标记拆出来，交给本机 `/img` 代理作为请求头，避免把带标记的 URL 原样发给图片站。
 */
function splitImageMarkers(src: string): {
  url: string
  ref?: string
  ua?: string
  cookie?: string
} {
  let cut = -1
  for (let i = 0; i < src.length; i += 1) {
    if (src[i] !== '@') continue
    const rest = src.slice(i + 1).toLowerCase()
    if (IMAGE_MARKER_KEYS.some((key) => rest.startsWith(key))) {
      cut = i
      break
    }
  }
  if (cut < 0) return { url: src.trim() }
  const result: { url: string; ref?: string; ua?: string; cookie?: string } = {
    url: src.slice(0, cut).trim(),
  }
  for (const segment of src.slice(cut + 1).split('@')) {
    const idx = segment.indexOf('=')
    if (idx <= 0) continue
    const name = segment.slice(0, idx).trim().toLowerCase()
    const value = segment.slice(idx + 1).trim()
    if (!value) continue
    if (name === 'referer' || name === 'origin') result.ref = value
    else if (name === 'user-agent' || name === 'ua') result.ua = value
    else if (name === 'cookie') result.cookie = value
  }
  return result
}

export function proxyImage(
  url: string | null | undefined,
  proxy: string | null | undefined,
): string {
  const src = (url ?? '').trim()
  if (!src) return ''
  // 非 HTTP(S)（data: / blob: / clan: / 相对路径）不做代理
  if (!/^https?:\/\//i.test(src)) return src
  const prefix = (proxy ?? '').trim()
  if (!prefix) return src
  // 已经是我们本机代理地址时不重复拼接
  if (src.startsWith(prefix)) return src
  const { url: clean, ref, ua, cookie } = splitImageMarkers(src)
  if (!/^https?:\/\//i.test(clean)) return src
  let proxied = prefix + encodeURIComponent(clean)
  if (ref) proxied += `&ref=${encodeURIComponent(ref)}`
  if (ua) proxied += `&ua=${encodeURIComponent(ua)}`
  if (cookie) proxied += `&cookie=${encodeURIComponent(cookie)}`
  return proxied
}
