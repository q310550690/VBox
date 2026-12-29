/* VBox 应用型插件 SDK（宿主注入到插件入口 HTML 的 head 中）。
 * 契约见 src/docs/plugins/vbox-api.d.ts；只通过 postMessage 与宿主通信，
 * 插件页面自身没有 Tauri IPC、Node 或宿主 Cookie 的访问权。 */
(function () {
  'use strict'

  var boot = window.__VBOX_BOOT__ || {
    sessionId: '',
    pluginId: '',
    name: '',
    version: '',
    sdkVersion: '1.12.0',
    hostVersion: '',
    isDev: false,
    permissions: [],
  }
  var parentWindow = window.parent
  var seq = 0
  var pending = new Map()
  var themeListeners = new Set()
  var downloadListeners = new Set()
  var playerHandles = new Map()
  var controlsHandles = new Map()
  var controlsVisibilityListeners = new Set()
  var controlsVisibilityKnown = false
  var controlsVisibleState = false
  var autoControlsHover = false
  var danmakuHandles = new Set()
  var trackListeners = new Set()
  var pendingPlayerEvents = new Map()
  var controlsActivityBound = false
  var controlsActivityHandlers = null
  var lastControlsActivityAt = 0
  var controlsActivityTimer = null
  var controlsActivityPointerPending = false
  var themeMode = 'dark'
  var themeTokens = {}
  var appliedTokens = new Set()
  var CAPABILITIES = [
    'net',
    'crypto',
    'media.image',
    'media.prefetch',
    'media.stream',
    'player.overlay',
    'player.embed',
    'player.controls',
    'player.surface',
    'player.tracks',
    'player.cache',
    'danmaku',
    'download',
    'filters',
    'storage',
    'history',
    'favorites',
    'auth.login',
    'files.pick',
    'ui',
    'ui.kit',
    'log',
    'theme',
    'system.clock',
  ]

  function rpcError(code, message, details) {
    var error = new Error(message || code)
    error.code = code || 'E_INTERNAL'
    if (details !== undefined) error.details = details
    return error
  }

  function postToHost(message) {
    try {
      parentWindow.postMessage(message, '*')
    } catch (error) {
      /* 宿主已关闭时忽略 */
    }
  }

  function rpc(method, params) {
    return new Promise(function (resolve, reject) {
      var id = String(++seq)
      pending.set(id, { resolve: resolve, reject: reject })
      postToHost({ source: 'vbox-plugin', type: 'call', id: id, method: method, params: params || {} })
    })
  }

  function fire(method, params) {
    rpc(method, params).catch(function () {})
  }

  window.addEventListener('message', function (event) {
    if (event.source !== parentWindow) return
    var message = event.data
    if (!message || message.source !== 'vbox-host') return
    if (message.type === 'reply') {
      var waiter = pending.get(message.id)
      if (!waiter) return
      pending.delete(message.id)
      if (message.ok) {
        waiter.resolve(message.result)
      } else {
        var detail = message.error || {}
        waiter.reject(rpcError(detail.code, detail.message, detail.details))
      }
      return
    }
    if (message.type === 'event') handleHostEvent(message.event, message.payload)
  })

  /* ---------------- 主题 ---------------- */

  function applyTokens(tokens) {
    if (!tokens || typeof tokens !== 'object') return
    var next = {}
    Object.keys(tokens).forEach(function (key) {
      if (key.indexOf('--') !== 0) return
      var value = tokens[key]
      if (typeof value !== 'string') return
      next[key] = value
      try {
        document.documentElement.style.setProperty(key, value)
      } catch (error) {
        /* 非法 token 值忽略 */
      }
    })
    appliedTokens.forEach(function (key) {
      if (!(key in next)) {
        try {
          document.documentElement.style.removeProperty(key)
        } catch (error) {
          /* 忽略 */
        }
      }
    })
    appliedTokens = new Set(Object.keys(next))
    themeTokens = next
  }

  function handleHostEvent(name, payload) {
    if (name === 'theme') {
      if (payload && (payload.mode === 'light' || payload.mode === 'dark')) themeMode = payload.mode
      try {
        document.documentElement.setAttribute('data-vbox-theme', themeMode)
        document.documentElement.style.colorScheme = themeMode
      } catch (error) {
        /* 忽略 */
      }
      if (payload) applyTokens(payload.tokens)
      themeListeners.forEach(function (listener) {
        try {
          listener(themeMode)
        } catch (error) {
          report('error', ['theme listener error: ' + error])
        }
      })
      return
    }
    if (name === 'navigate') {
      var page = String((payload && payload.page) || '').replace(/^\/+/, '')
      var hash = page ? '#/' + page : '#/'
      try {
        if (window.location.hash !== hash) window.location.hash = hash
      } catch (error) {
        /* 忽略 */
      }
      return
    }
    if (name === 'player') {
      handlePlayerEvent(payload || {})
      return
    }
    if (name === 'player-controls') {
      handlePlayerControlsEvent(payload || {})
      return
    }
    if (name === 'fullscreen') {
      try {
        if (payload && payload.active) document.documentElement.setAttribute('data-player-fullscreen', '')
        else document.documentElement.removeAttribute('data-player-fullscreen')
      } catch (error) {
        /* 忽略 */
      }
      return
    }
    if (name === 'controls-visible') {
      try {
        var controlsVisible = Boolean(payload && payload.visible)
        controlsVisibleState = controlsVisible
        controlsVisibilityKnown = true
        document.documentElement.setAttribute(
          'data-player-controls',
          controlsVisible ? 'visible' : 'hidden',
        )
        window.dispatchEvent(
          new CustomEvent('vbox:controls-visible', { detail: { visible: controlsVisible } }),
        )
        controlsVisibilityListeners.forEach(function (listener) {
          try {
            listener(controlsVisible)
          } catch (error) {
            report('error', ['controls visibility listener error: ' + error])
          }
        })
      } catch (error) {
        /* 忽略 */
      }
      return
    }
    if (name === 'player-tracks') {
      handlePlayerTracksEvent(payload || {})
      return
    }
    if (name === 'download') {
      downloadListeners.forEach(function (listener) {
        try {
          listener(payload && payload.task)
        } catch (error) {
          report('error', ['download listener error: ' + error])
        }
      })
    }
  }

  /* ---------------- 开发者控制台 ---------------- */

  function serializeArg(value) {
    if (typeof value === 'string') return value.length > 4000 ? value.slice(0, 4000) + '…' : value
    if (value instanceof Error) return value.stack || value.message || String(value)
    try {
      var text = JSON.stringify(value)
      if (text !== undefined) return text.length > 4000 ? text.slice(0, 4000) + '…' : text
    } catch (error) {
      /* 循环引用等 */
    }
    try {
      return String(value)
    } catch (error) {
      return '[unserializable]'
    }
  }

  function report(level, args) {
    fire('log', {
      level: level,
      args: (args || []).map(serializeArg),
    })
  }

  if (boot.isDev) {
    ;['debug', 'info', 'warn', 'error'].forEach(function (level) {
      var original = console[level]
      console[level] = function () {
        try {
          report(level, Array.prototype.slice.call(arguments))
        } catch (error) {
          /* 忽略 */
        }
        if (original) original.apply(console, arguments)
      }
    })
    window.addEventListener('error', function (event) {
      report('error', ['Uncaught: ' + (event.message || event.error)])
    })
    window.addEventListener('unhandledrejection', function (event) {
      var reason = event.reason
      report('error', ['Unhandled rejection: ' + (reason && reason.message ? reason.message : reason)])
    })
  }

  /* ---------------- 网络 ---------------- */

  function buildUrl(url, query) {
    var parsed
    try {
      parsed = new URL(String(url))
    } catch (error) {
      throw rpcError('E_INVALID_ARGUMENT', '无效的请求地址')
    }
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
      throw rpcError('E_NOT_ALLOWED', '只允许 http/https 请求')
    }
    if (query && typeof query === 'object') {
      Object.keys(query).forEach(function (key) {
        var value = query[key]
        if (value === null || value === undefined) return
        parsed.searchParams.append(key, String(value))
      })
    }
    return parsed.toString()
  }

  function bytesToBase64(bytes) {
    var chunks = []
    var step = 0x8000
    for (var i = 0; i < bytes.length; i += step) {
      var part = bytes.subarray(i, i + step)
      var text = ''
      for (var j = 0; j < part.length; j++) text += String.fromCharCode(part[j])
      chunks.push(text)
    }
    return btoa(chunks.join(''))
  }

  function base64ToBytes(text) {
    var binary = atob(text || '')
    var bytes = new Uint8Array(binary.length)
    for (var i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i)
    return bytes
  }

  function encodeBody(body) {
    if (body === null || body === undefined) return { body: null, bodyEncoding: null }
    if (typeof body === 'string') return { body: body, bodyEncoding: 'utf8' }
    if (typeof URLSearchParams !== 'undefined' && body instanceof URLSearchParams) {
      return { body: body.toString(), bodyEncoding: 'utf8' }
    }
    if (typeof ArrayBuffer !== 'undefined' && body instanceof ArrayBuffer) {
      return { body: bytesToBase64(new Uint8Array(body)), bodyEncoding: 'base64' }
    }
    if (typeof ArrayBuffer !== 'undefined' && ArrayBuffer.isView(body)) {
      return {
        body: bytesToBase64(new Uint8Array(body.buffer, body.byteOffset, body.byteLength)),
        bodyEncoding: 'base64',
      }
    }
    return { body: String(body), bodyEncoding: 'utf8' }
  }

  function decodeResponse(response, responseType) {
    var bytes = base64ToBytes(response.bodyBase64 || '')
    if (responseType === 'bytes') return bytes.buffer
    var text = new TextDecoder('utf-8').decode(bytes)
    if (responseType === 'json') {
      try {
        return JSON.parse(text)
      } catch (error) {
        throw rpcError('E_DECODE', '响应不是合法 JSON')
      }
    }
    return text
  }

  var net = {
    request: function (request) {
      var req = request || {}
      var responseType = req.responseType || 'text'
      return Promise.resolve()
        .then(function () {
          var encoded = encodeBody(req.body)
          return rpc('net.request', {
            request: {
              url: buildUrl(req.url, req.query),
              method: req.method || 'GET',
              headers: req.headers || {},
              body: encoded.body,
              bodyEncoding: encoded.bodyEncoding,
              timeoutMs: req.timeoutMs || 15000,
              responseType: responseType,
              redirect: req.redirect === 'manual' ? 'manual' : 'follow',
            },
          })
        })
        .then(function (response) {
          return {
            status: response.status,
            statusText: response.statusText,
            headers: response.headers || {},
            data: decodeResponse(response, responseType),
            url: response.url,
          }
        })
    },
    json: function (url, init) {
      var options = Object.assign({}, init || {}, { url: url, responseType: 'json' })
      return net.request(options).then(function (response) {
        if (response.status < 200 || response.status >= 300) {
          throw rpcError('E_HTTP', 'HTTP ' + response.status, { status: response.status })
        }
        return response.data
      })
    },
    text: function (url, init) {
      var options = Object.assign({}, init || {}, { url: url, responseType: 'text' })
      return net.request(options).then(function (response) {
        if (response.status < 200 || response.status >= 300) {
          throw rpcError('E_HTTP', 'HTTP ' + response.status, { status: response.status })
        }
        return response.data
      })
    },
  }

  /* ---------------- 媒体 / 播放器 ---------------- */

  function normalizeMediaSource(source) {
    if (typeof source === 'string') return { url: source }
    var value = source || {}
    return {
      url: String(value.url || ''),
      headers: value.headers || undefined,
      referer: value.referer || undefined,
      userAgent: value.userAgent || undefined,
      decryptKey: typeof value.decryptKey === 'string' ? value.decryptKey : undefined,
    }
  }

  function normalizeMediaAccessOptions(input) {
    var src = input && typeof input === 'object' && !Array.isArray(input) ? input : {}
    var out = {}
    if (hasOwnKey(src, 'cache') && src.cache !== undefined) out.cache = String(src.cache)
    if (hasOwnKey(src, 'ttlSec') && src.ttlSec !== undefined) out.ttlSec = Number(src.ttlSec)
    return out
  }

  function normalizeMediaPrefetchOptions(input) {
    var src = input && typeof input === 'object' && !Array.isArray(input) ? input : {}
    var out = { load: src.load !== false }
    if (hasOwnKey(src, 'cache') && src.cache !== undefined) out.cache = String(src.cache)
    if (hasOwnKey(src, 'ttlSec') && src.ttlSec !== undefined) out.ttlSec = Number(src.ttlSec)
    if (hasOwnKey(src, 'concurrency') && src.concurrency !== undefined) out.concurrency = Number(src.concurrency)
    return out
  }

  function prefetchLoadImages(urls, concurrency) {
    return new Promise(function (resolve) {
      if (!urls.length) {
        resolve({ loaded: 0, failed: 0 })
        return
      }
      if (typeof Image === 'undefined') {
        resolve({ loaded: 0, failed: urls.length })
        return
      }
      var limit = Math.min(16, Math.max(1, Math.floor(concurrency || 6)))
      var next = 0
      var active = 0
      var loaded = 0
      var failed = 0
      function loadOne(url) {
        return new Promise(function (done) {
          var img = new Image()
          var settled = false
          var timer = setTimeout(function () {
            finish(false)
          }, 15000)
          function finish(ok) {
            if (settled) return
            settled = true
            clearTimeout(timer)
            img.onload = null
            img.onerror = null
            done(ok)
          }
          img.onload = function () {
            finish(true)
          }
          img.onerror = function () {
            finish(false)
          }
          try {
            if ('decoding' in img) img.decoding = 'async'
            img.src = url
          } catch (error) {
            finish(false)
          }
        })
      }
      function run() {
        if (active === 0 && next >= urls.length) {
          resolve({ loaded: loaded, failed: failed })
          return
        }
        while (active < limit && next < urls.length) {
          var url = urls[next++]
          active += 1
          loadOne(url).then(function (ok) {
            active -= 1
            if (ok) loaded += 1
            else failed += 1
            run()
          })
        }
      }
      run()
    })
  }

  var media = {
    image: function (source, options) {
      if (!supports('media.image')) {
        return Promise.reject(rpcError('E_NOT_SUPPORTED', '当前宿主不支持 media.image'))
      }
      return rpc('media.image', {
        source: normalizeMediaSource(source),
        options: normalizeMediaAccessOptions(options || {}),
      })
    },
    /**
     * 批量把远程图片解析成宿主代理地址，并在默认情况下用 Image 并行预热浏览器缓存
     * （协调并发 1-16，默认 6）；宿主磁盘缓存策略由 cache / ttlSec 控制。
     */
    prefetch: function (sources, options) {
      if (!supports('media.prefetch')) {
        return Promise.reject(rpcError('E_NOT_SUPPORTED', '当前宿主不支持 media.prefetch'))
      }
      if (!Array.isArray(sources)) {
        return Promise.reject(rpcError('E_INVALID_ARGUMENT', 'media.prefetch 需要 sources 数组'))
      }
      if (sources.length > 64) {
        return Promise.reject(rpcError('E_INVALID_ARGUMENT', 'media.prefetch 单次最多 64 张图片'))
      }
      var opts = normalizeMediaPrefetchOptions(options || {})
      var rpcOptions = {}
      if (hasOwnKey(opts, 'cache')) rpcOptions.cache = opts.cache
      if (hasOwnKey(opts, 'ttlSec')) rpcOptions.ttlSec = opts.ttlSec
      return rpc('media.prefetch', {
        sources: sources.map(function (item) {
          return normalizeMediaSource(item)
        }),
        options: rpcOptions,
      }).then(function (result) {
        var urls = result && Array.isArray(result.urls) ? result.urls.map(String) : []
        if (opts.load === false) return { urls: urls, loaded: 0, failed: 0 }
        return prefetchLoadImages(urls, opts.concurrency).then(function (stats) {
          return { urls: urls, loaded: stats.loaded, failed: stats.failed }
        })
      })
    },
    stream: function (source) {
      if (!supports('media.stream')) {
        return Promise.reject(rpcError('E_NOT_SUPPORTED', '当前宿主不支持 media.stream'))
      }
      return rpc('media.stream', { source: normalizeMediaSource(source) }).then(function (result) {
        var released = false
        var token = result && result.sessionId ? result.sessionId : ''
        return {
          url: result ? result.url : '',
          expiresAt: result ? result.expiresAt : 0,
          release: function () {
            if (released || !token) return Promise.resolve()
            released = true
            return rpc('media.streamRelease', { sessionId: token })
          },
        }
      })
    },
  }

  function createPlayerHandle(handleId, initialState, tracker) {
    var listeners = { state: new Set(), progress: new Set(), ended: new Set(), error: new Set() }
    var handle = {
      id: handleId,
      state: initialState || 'opening',
      play: function () {
        return rpc('player.handle', { handleId: handleId, action: 'play' })
      },
      pause: function () {
        return rpc('player.handle', { handleId: handleId, action: 'pause' })
      },
      toggle: function () {
        return rpc('player.handle', { handleId: handleId, action: 'toggle' })
      },
      seek: function (seconds) {
        return rpc('player.handle', { handleId: handleId, action: 'seek', value: Number(seconds) || 0 })
      },
      setVolume: function (volume) {
        return rpc('player.handle', { handleId: handleId, action: 'setVolume', value: Number(volume) || 0 })
      },
      setMuted: function (muted) {
        return rpc('player.handle', { handleId: handleId, action: 'setMuted', value: Boolean(muted) })
      },
      setRate: function (rate) {
        return rpc('player.handle', { handleId: handleId, action: 'setRate', value: Number(rate) })
      },
      stop: function () {
        // 立刻停掉 rect 追踪 / 冻结覆盖，避免切换视频时滚动事件又触发旧画面的冻结层。
        if (tracker) tracker.stop()
        cancelFreeze()
        return rpc('player.handle', { handleId: handleId, action: 'stop' })
      },
      on: function (event, listener) {
        if (!listeners[event]) throw rpcError('E_INVALID_ARGUMENT', '未知事件: ' + event)
        if (typeof listener !== 'function') throw rpcError('E_INVALID_ARGUMENT', 'listener 必须是函数')
        listeners[event].add(listener)
        // 播放器事件可能早于 handle 返回、或早于监听器注册到达；注册时补发一次。
        var record = playerHandles.get(handleId)
        if (record && record.pending.length) {
          var rest = []
          record.pending.forEach(function (item) {
            if (item.event === event) applyPlayerEvent(record, item)
            else rest.push(item)
          })
          record.pending = rest
        }
        return function () {
          listeners[event].delete(listener)
        }
      },
    }
    playerHandles.set(handleId, {
      handle: handle,
      listeners: listeners,
      tracker: tracker || null,
      pending: pendingPlayerEvents.get(handleId) || [],
    })
    pendingPlayerEvents.delete(handleId)
    return handle
  }

  function handlePlayerEvent(payload) {
    var record = playerHandles.get(payload.handleId)
    if (!record) {
      var queue = pendingPlayerEvents.get(payload.handleId) || []
      if (queue.length < 200) queue.push(payload)
      pendingPlayerEvents.set(payload.handleId, queue)
      return
    }
    applyPlayerEvent(record, payload)
  }

  function applyPlayerEvent(record, payload) {
    var eventName = payload.event
    var data = payload.data
    if (eventName === 'state') {
      record.handle.state = data
      dispatchListeners(record.listeners.state, data)
      // 新建句柄时宿主可能先补发一次旧的 idle 状态；不能因此停掉 rect 追踪，
      // 否则之后的播放/滚动降级（player.scroll）都不会再触发。
      if (data === 'ended' || data === 'error') {
        if (record.tracker) record.tracker.stop()
        cancelFreeze()
      }
    } else if (eventName === 'progress') {
      dispatchListeners(record.listeners.progress, data)
    } else if (eventName === 'ended') {
      record.handle.state = 'ended'
      if (record.tracker) record.tracker.stop()
      cancelFreeze()
      dispatchListeners(record.listeners.ended)
    } else if (eventName === 'error') {
      record.handle.state = 'error'
      if (record.tracker) record.tracker.stop()
      cancelFreeze()
      dispatchListeners(record.listeners.error, rpcError(data && data.code, data && data.message, data && data.details))
    }
  }

  function dispatchListeners(set, payload) {
    set.forEach(function (listener) {
      try {
        listener(payload)
      } catch (error) {
        report('error', ['player listener error: ' + error])
      }
    })
  }

  function measureElement(element) {
    var rect = element.getBoundingClientRect()
    // clip：元素被所有 overflow 裁剪祖先 + iframe 视口裁切后的可见区域。
    // 宿主用它决定 CSS 挖洞 / 冻结帧的可见范围；完整 rect 仍用于 mpv 定位与缩放。
    var x0 = Math.max(0, rect.left)
    var y0 = Math.max(0, rect.top)
    var x1 = Math.min(window.innerWidth || rect.right, rect.right)
    var y1 = Math.min(window.innerHeight || rect.bottom, rect.bottom)
    var radius = 0
    var readRadius = function (cs) {
      try {
        var value = cs.borderTopLeftRadius || ''
        if (value.indexOf('px') >= 0) {
          var parsed = parseFloat(value)
          if (isFinite(parsed) && parsed > radius) radius = parsed
        }
      } catch (error) {
        /* 忽略无法解析的圆角 */
      }
    }
    try {
      readRadius(window.getComputedStyle(element))
    } catch (error) {
      /* 忽略 */
    }
    var node = element.parentElement
    while (node && node !== document.documentElement) {
      var cs = null
      try {
        cs = window.getComputedStyle(node)
      } catch (error) {
        cs = null
      }
      if (cs) {
        var nr = node.getBoundingClientRect()
        if (cs.overflowX && cs.overflowX !== 'visible') {
          if (nr.left > x0) x0 = nr.left
          if (nr.right < x1) x1 = nr.right
          readRadius(cs)
        }
        if (cs.overflowY && cs.overflowY !== 'visible') {
          if (nr.top > y0) y0 = nr.top
          if (nr.bottom < y1) y1 = nr.bottom
          readRadius(cs)
        }
      }
      node = node.parentElement
    }
    return {
      x: rect.left,
      y: rect.top,
      width: rect.width,
      height: rect.height,
      radius: radius,
      clip: {
        x: x0,
        y: y0,
        width: Math.max(0, x1 - x0),
        height: Math.max(0, y1 - y0),
      },
    }
  }

  function createRectTracker(element, handleId, initial) {
    var active = true
    var last = initial
    function same(a, b) {
      if (!a || !b) return a === b
      if (
        !(
          Math.abs(a.x - b.x) <= 0.5 &&
          Math.abs(a.y - b.y) <= 0.5 &&
          Math.abs(a.width - b.width) <= 0.5 &&
          Math.abs(a.height - b.height) <= 0.5
        )
      ) {
        return false
      }
      var ac = a.clip
      var bc = b.clip
      if (!ac || !bc) return ac === bc
      if (Math.abs((a.radius || 0) - (b.radius || 0)) > 0.5) return false
      return (
        Math.abs(ac.x - bc.x) <= 0.5 &&
        Math.abs(ac.y - bc.y) <= 0.5 &&
        Math.abs(ac.width - bc.width) <= 0.5 &&
        Math.abs(ac.height - bc.height) <= 0.5
      )
    }
    function tick() {
      if (!active) return
      var rect = measureElement(element)
      if (!last || !same(last, rect)) {
        last = rect
        // 使用 fire 语义：尺寸变化不是必须成功的操作，宿主切换播放器时旧句柄会被忽略。
        rpc('player.rect', { handleId: handleId, rect: rect }).catch(function () {})
      }
      window.requestAnimationFrame(tick)
    }
    window.requestAnimationFrame(tick)
    return {
      stop: function () {
        active = false
      },
      isActive: function () {
        return active
      },
      element: element,
    }
  }

  /* ---------------- 宿主播放控制条（player.controls） ---------------- */

  function hasOwnKey(object, key) {
    return Object.prototype.hasOwnProperty.call(object, key)
  }

  function copyControlsOptions(input, partial) {
    var src = input && typeof input === 'object' && !Array.isArray(input) ? input : {}
    var out = {}
    if (hasOwnKey(src, 'buttons') && src.buttons !== undefined) {
      out.buttons = Array.isArray(src.buttons)
        ? src.buttons.filter(function (item) { return typeof item === 'string' })
        : src.buttons
    }
    if (hasOwnKey(src, 'episodes')) {
      out.episodes = Array.isArray(src.episodes)
        ? src.episodes.map(function (item) {
            return { title: String((item && item.title) || '') }
          })
        : src.episodes
    }
    if (hasOwnKey(src, 'episodesExternal')) out.episodesExternal = Boolean(src.episodesExternal)
    if (hasOwnKey(src, 'activeEpisode')) out.activeEpisode = src.activeEpisode
    if (hasOwnKey(src, 'prevDisabled')) out.prevDisabled = Boolean(src.prevDisabled)
    if (hasOwnKey(src, 'nextDisabled')) out.nextDisabled = Boolean(src.nextDisabled)
    if (hasOwnKey(src, 'danmakuInput')) out.danmakuInput = Boolean(src.danmakuInput)
    if (hasOwnKey(src, 'danmakuInputPlaceholder') && typeof src.danmakuInputPlaceholder === 'string') {
      out.danmakuInputPlaceholder = src.danmakuInputPlaceholder
    }
    if (hasOwnKey(src, 'qualities')) {
      out.qualities = Array.isArray(src.qualities)
        ? src.qualities.map(function (item) {
            var quality = {
              id: String((item && item.id) || ''),
              label: String((item && item.label) || ''),
            }
            if (item && typeof item.detail === 'string') quality.detail = item.detail
            if (item && typeof item.badge === 'string') quality.badge = item.badge
            return quality
          })
        : src.qualities
    }
    if (hasOwnKey(src, 'activeQuality')) out.activeQuality = src.activeQuality
    if (hasOwnKey(src, 'loop')) out.loop = Boolean(src.loop)
    if (hasOwnKey(src, 'danmaku')) out.danmaku = Boolean(src.danmaku)
    if (hasOwnKey(src, 'danmakuSettings')) out.danmakuSettings = Boolean(src.danmakuSettings)
    if (hasOwnKey(src, 'danmakuOpacity')) out.danmakuOpacity = Number(src.danmakuOpacity)
    if (hasOwnKey(src, 'danmakuSpeed')) out.danmakuSpeed = Number(src.danmakuSpeed)
    if (hasOwnKey(src, 'danmakuFontSize')) out.danmakuFontSize = Number(src.danmakuFontSize)
    if (hasOwnKey(src, 'danmakuArea') && typeof src.danmakuArea === 'string') {
      out.danmakuArea = src.danmakuArea
    }
    if (hasOwnKey(src, 'danmakuFontFamily') && typeof src.danmakuFontFamily === 'string') {
      out.danmakuFontFamily = src.danmakuFontFamily
    }
    if (hasOwnKey(src, 'danmakuFontWeight')) out.danmakuFontWeight = Number(src.danmakuFontWeight)
    if (hasOwnKey(src, 'danmakuColor') && typeof src.danmakuColor === 'string') {
      out.danmakuColor = src.danmakuColor
    }
    if (hasOwnKey(src, 'miniProgress')) out.miniProgress = Boolean(src.miniProgress)
    if (hasOwnKey(src, 'downloadState') && typeof src.downloadState === 'string') {
      out.downloadState = src.downloadState
    }
    if (hasOwnKey(src, 'introSec')) {
      out.introSec =
        typeof src.introSec === 'number' && isFinite(src.introSec) ? src.introSec : null
    }
    if (hasOwnKey(src, 'outroSec')) {
      out.outroSec =
        typeof src.outroSec === 'number' && isFinite(src.outroSec) ? src.outroSec : null
    }
    if (hasOwnKey(src, 'chapters')) {
      out.chapters = Array.isArray(src.chapters)
        ? src.chapters.map(function (item) {
            var chapter = { startSec: Number(item && item.startSec) }
            if (item && item.endSec !== undefined && item.endSec !== null) {
              chapter.endSec = Number(item.endSec)
            }
            if (item && typeof item.title === 'string') chapter.title = item.title
            return chapter
          })
        : src.chapters
    }
    if (hasOwnKey(src, 'highlightPoints')) {
      out.highlightPoints = Array.isArray(src.highlightPoints)
        ? src.highlightPoints.map(function (item) {
            return {
              timeSec: Number(item && item.timeSec),
              value: Number(item && item.value),
            }
          })
        : src.highlightPoints
    }
    if (hasOwnKey(src, 'hidden')) out.hidden = Boolean(src.hidden)
    if (hasOwnKey(src, 'loading')) out.loading = Boolean(src.loading)
    if (hasOwnKey(src, 'hovering')) out.hovering = Boolean(src.hovering)
    return partial ? out : out
  }

  function flushControlsActivity() {
    if (controlsActivityTimer !== null) {
      clearTimeout(controlsActivityTimer)
      controlsActivityTimer = null
    }
    var pointer = controlsActivityPointerPending
    controlsActivityPointerPending = false
    if (!controlsHandles.size) return
    lastControlsActivityAt = Date.now()
    controlsHandles.forEach(function (_record, controlsId) {
      rpc('player.controls.activity', {
        controlsId: controlsId,
        pointer: pointer,
      }).catch(function () {})
    })
  }

  function sendControlsActivity(pointer) {
    if (!controlsHandles.size) return
    if (pointer === true) controlsActivityPointerPending = true
    var now = Date.now()
    var wait = 120 - (now - lastControlsActivityAt)
    if (wait <= 0) {
      flushControlsActivity()
      return
    }
    if (controlsActivityTimer === null) {
      controlsActivityTimer = setTimeout(flushControlsActivity, wait)
    }
  }

  function sendNonPointerControlsActivity() {
    sendControlsActivity(false)
  }

  function closestControlsHoverTarget(target) {
    var el = target && target.nodeType === 1 ? target : target && target.parentElement
    if (!el || typeof el.closest !== 'function') return false
    try {
      return Boolean(el.closest('[data-vbox-controls-hover]'))
    } catch (error) {
      return false
    }
  }

  function applyAutoControlsHover(over) {
    if (over === autoControlsHover) return
    autoControlsHover = over
    controlsHandles.forEach(function (record, controlsId) {
      var next = Boolean(record.manualHovering || autoControlsHover)
      if (next === record.hovering) return
      record.hovering = next
      rpc('player.controls.update', {
        controlsId: controlsId,
        patch: { hovering: next },
      }).catch(function () {})
    })
  }

  function onControlsPointerActivity(event) {
    applyAutoControlsHover(closestControlsHoverTarget(event && event.target))
    sendControlsActivity(true)
  }

  function onControlsPointerOut(event) {
    if (event && event.relatedTarget) return
    applyAutoControlsHover(false)
  }

  function onControlsWindowBlur(event) {
    if (event && event.target !== window) return
    applyAutoControlsHover(false)
  }

  function bindControlsActivity() {
    if (controlsActivityBound) return
    controlsActivityBound = true
    controlsActivityHandlers = {
      pointermove: onControlsPointerActivity,
      pointerdown: onControlsPointerActivity,
      touchstart: sendNonPointerControlsActivity,
      keydown: sendNonPointerControlsActivity,
      wheel: sendNonPointerControlsActivity,
      pointerout: onControlsPointerOut,
      blur: onControlsWindowBlur,
    }
    Object.keys(controlsActivityHandlers).forEach(function (type) {
      window.addEventListener(type, controlsActivityHandlers[type], true)
    })
  }

  function unbindControlsActivity() {
    if (!controlsActivityBound || !controlsActivityHandlers) return
    controlsActivityBound = false
    Object.keys(controlsActivityHandlers).forEach(function (type) {
      window.removeEventListener(type, controlsActivityHandlers[type], true)
    })
    controlsActivityHandlers = null
    if (controlsActivityTimer !== null) {
      clearTimeout(controlsActivityTimer)
      controlsActivityTimer = null
    }
    controlsActivityPointerPending = false
    autoControlsHover = false
  }

  function handlePlayerControlsEvent(payload) {
    var record = controlsHandles.get(payload && payload.controlsId)
    if (!record) return
    var action = payload.action
    if (!action || typeof action !== 'object') return
    record.listeners.action.forEach(function (listener) {
      try {
        listener(action)
      } catch (error) {
        report('error', ['player controls listener error: ' + error])
      }
    })
  }

  var playerControls = {
    mount: function (options) {
      if (!supports('player.controls')) {
        return Promise.reject(rpcError('E_NOT_SUPPORTED', '当前宿主不支持 player.controls'))
      }
      var normalizedOptions = copyControlsOptions(options || {}, false)
      return rpc('player.controls.mount', {
        options: normalizedOptions,
      }).then(function (result) {
        var controlsId = result && result.controlsId
        if (!controlsId) throw rpcError('E_INTERNAL', '宿主未返回控制条 id')
        var manualHovering = Boolean(normalizedOptions.hovering)
        var record = {
          listeners: { action: new Set() },
          manualHovering: manualHovering,
          hovering: Boolean(manualHovering || autoControlsHover),
        }
        controlsHandles.set(controlsId, record)
        bindControlsActivity()
        return {
          id: controlsId,
          update: function (patch) {
            var normalizedPatch = copyControlsOptions(patch || {}, true)
            if (hasOwnKey(normalizedPatch, 'hovering')) {
              record.manualHovering = Boolean(normalizedPatch.hovering)
              normalizedPatch.hovering = Boolean(record.manualHovering || autoControlsHover)
              record.hovering = normalizedPatch.hovering
            }
            return rpc('player.controls.update', {
              controlsId: controlsId,
              patch: normalizedPatch,
            }).then(function () {})
          },
          setHidden: function (hidden) {
            return rpc('player.controls.update', {
              controlsId: controlsId,
              patch: { hidden: Boolean(hidden) },
            }).then(function () {})
          },
          on: function (event, listener) {
            if (event !== 'action') throw rpcError('E_INVALID_ARGUMENT', '未知事件: ' + event)
            if (typeof listener !== 'function') throw rpcError('E_INVALID_ARGUMENT', 'listener 必须是函数')
            record.listeners.action.add(listener)
            return function () {
              record.listeners.action.delete(listener)
            }
          },
          destroy: function () {
            if (!controlsHandles.has(controlsId)) return Promise.resolve()
            controlsHandles.delete(controlsId)
            if (!controlsHandles.size) unbindControlsActivity()
            record.listeners.action.clear()
            return rpc('player.controls.destroy', { controlsId: controlsId }).then(function () {})
          },
        }
      })
    },
    /** 监听宿主控制条整体显隐；注册后若宿主已同步过状态会立即回调一次。 */
    onVisibility: function (listener) {
      if (typeof listener !== 'function') {
        throw rpcError('E_INVALID_ARGUMENT', 'listener 必须是函数')
      }
      controlsVisibilityListeners.add(listener)
      if (controlsVisibilityKnown) {
        try {
          listener(controlsVisibleState)
        } catch (error) {
          report('error', ['controls visibility listener error: ' + error])
        }
      }
      return function () {
        controlsVisibilityListeners.delete(listener)
      }
    },
  }

  /* ---------------- 弹幕叠加层（danmaku） ---------------- */

  function copyDanmakuItems(items) {
    if (!Array.isArray(items)) return items
    return items.map(function (item) {
      var src = item && typeof item === 'object' ? item : {}
      var out = {
        timeMs: Number(src.timeMs) || 0,
        text: String(src.text || ''),
      }
      if (typeof src.id === 'string') out.id = src.id
      if (src.mode !== undefined) out.mode = src.mode
      if (src.color !== undefined) out.color = src.color
      if (typeof src.fontSize === 'number') out.fontSize = src.fontSize
      return out
    })
  }

  function copyDanmakuOptions(input) {
    var src = input && typeof input === 'object' && !Array.isArray(input) ? input : {}
    var out = {}
    if (hasOwnKey(src, 'items')) out.items = copyDanmakuItems(src.items)
    if (hasOwnKey(src, 'append')) out.append = copyDanmakuItems(src.append)
    if (hasOwnKey(src, 'enabled')) out.enabled = Boolean(src.enabled)
    if (hasOwnKey(src, 'speed')) out.speed = Number(src.speed)
    if (hasOwnKey(src, 'fontSize')) out.fontSize = Number(src.fontSize)
    if (hasOwnKey(src, 'opacity')) out.opacity = Number(src.opacity)
    if (hasOwnKey(src, 'area') && typeof src.area === 'string') out.area = src.area
    if (hasOwnKey(src, 'fontFamily') && typeof src.fontFamily === 'string') {
      out.fontFamily = src.fontFamily
    }
    if (hasOwnKey(src, 'fontWeight')) out.fontWeight = Number(src.fontWeight)
    if (hasOwnKey(src, 'color') && typeof src.color === 'string') out.color = src.color
    return out
  }

  var danmaku = {
    mount: function (options) {
      if (!supports('danmaku')) {
        return Promise.reject(rpcError('E_NOT_SUPPORTED', '当前宿主不支持 danmaku'))
      }
      return rpc('danmaku.mount', { options: copyDanmakuOptions(options || {}) }).then(function (result) {
        var danmakuId = result && result.danmakuId
        if (!danmakuId) throw rpcError('E_INTERNAL', '宿主未返回弹幕叠加层 id')
        danmakuHandles.add(danmakuId)
        return {
          id: danmakuId,
          setItems: function (items) {
            return rpc('danmaku.update', {
              danmakuId: danmakuId,
              patch: { items: copyDanmakuItems(items) },
            }).then(function () {})
          },
          addItems: function (items) {
            return rpc('danmaku.update', {
              danmakuId: danmakuId,
              patch: { append: copyDanmakuItems(items) },
            }).then(function () {})
          },
          setEnabled: function (enabled) {
            return rpc('danmaku.update', {
              danmakuId: danmakuId,
              patch: { enabled: Boolean(enabled) },
            }).then(function () {})
          },
          update: function (patch) {
            return rpc('danmaku.update', {
              danmakuId: danmakuId,
              patch: copyDanmakuOptions(patch || {}),
            }).then(function () {})
          },
          clear: function () {
            return rpc('danmaku.update', {
              danmakuId: danmakuId,
              patch: { items: [] },
            }).then(function () {})
          },
          destroy: function () {
            if (!danmakuHandles.has(danmakuId)) return Promise.resolve()
            danmakuHandles.delete(danmakuId)
            return rpc('danmaku.destroy', { danmakuId: danmakuId }).then(function () {})
          },
        }
      })
    },
  }

  /* ---------------- 轨道（player.tracks） ---------------- */

  function normalizeTrackItem(value) {
    if (!value || typeof value !== 'object') return null
    var id = value.id === undefined || value.id === null ? '' : String(value.id)
    if (!id) return null
    var track = {
      id: id,
      label: typeof value.label === 'string' && value.label ? value.label : '轨道 ' + id,
      external: Boolean(value.external),
    }
    if (typeof value.lang === 'string' && value.lang) track.lang = value.lang
    if (typeof value.codec === 'string' && value.codec) track.codec = value.codec
    return track
  }

  function normalizePlayerTracksSnapshot(value) {
    var src = value && typeof value === 'object' ? value : {}
    return {
      audioTracks: (Array.isArray(src.audioTracks) ? src.audioTracks : [])
        .map(normalizeTrackItem)
        .filter(function (item) { return item !== null }),
      subtitleTracks: (Array.isArray(src.subtitleTracks) ? src.subtitleTracks : [])
        .map(normalizeTrackItem)
        .filter(function (item) { return item !== null }),
      activeAudioId:
        typeof src.activeAudioId === 'string' && src.activeAudioId ? src.activeAudioId : 'no',
      activeSubtitleId:
        typeof src.activeSubtitleId === 'string' && src.activeSubtitleId
          ? src.activeSubtitleId
          : 'no',
    }
  }

  function handlePlayerTracksEvent(payload) {
    var snapshot = normalizePlayerTracksSnapshot(payload)
    trackListeners.forEach(function (listener) {
      try {
        listener(snapshot)
      } catch (error) {
        report('error', ['player tracks listener error: ' + error])
      }
    })
  }

  function requireTracksCapability() {
    if (!supports('player.tracks')) {
      throw rpcError('E_NOT_SUPPORTED', '当前宿主不支持 player.tracks')
    }
  }

  function copyPickedFile(value) {
    if (!value || typeof value !== 'object') return null
    var path = typeof value.path === 'string' ? value.path : ''
    if (!path) return null
    var out = {
      path: path,
      name: typeof value.name === 'string' && value.name ? value.name : path,
    }
    if (typeof value.size === 'number' && isFinite(value.size)) out.size = value.size
    return out
  }

  var playerTracks = {
    get: function () {
      if (!supports('player.tracks')) {
        return Promise.reject(rpcError('E_NOT_SUPPORTED', '当前宿主不支持 player.tracks'))
      }
      return rpc('player.tracks.get', {}).then(normalizePlayerTracksSnapshot)
    },
    setAudio: function (id) {
      if (!supports('player.tracks')) {
        return Promise.reject(rpcError('E_NOT_SUPPORTED', '当前宿主不支持 player.tracks'))
      }
      return rpc('player.tracks.setAudio', { id: String(id) }).then(function () {})
    },
    setSubtitle: function (id) {
      if (!supports('player.tracks')) {
        return Promise.reject(rpcError('E_NOT_SUPPORTED', '当前宿主不支持 player.tracks'))
      }
      return rpc('player.tracks.setSubtitle', { id: String(id) }).then(function () {})
    },
    /** 打开宿主原生字幕选择框并加载到当前插件播放；取消返回 null */
    pickSubtitle: function () {
      if (!supports('player.tracks')) {
        return Promise.reject(rpcError('E_NOT_SUPPORTED', '当前宿主不支持 player.tracks'))
      }
      return rpc('player.tracks.pickSubtitle', {}).then(copyPickedFile)
    },
    /** 加载本会话通过宿主文件选择器选过的本地字幕文件 */
    addSubtitle: function (path) {
      if (!supports('player.tracks')) {
        return Promise.reject(rpcError('E_NOT_SUPPORTED', '当前宿主不支持 player.tracks'))
      }
      return rpc('player.tracks.addSubtitle', { path: String(path || '') }).then(function () {})
    },
    onChange: function (listener) {
      requireTracksCapability()
      if (typeof listener !== 'function') {
        throw rpcError('E_INVALID_ARGUMENT', 'listener 必须是函数')
      }
      trackListeners.add(listener)
      return function () {
        trackListeners.delete(listener)
      }
    },
  }

  /* ---------------- 统一文件选择（files.pick） ---------------- */

  function normalizeFilePickOptions(input, multiple) {
    var src = input && typeof input === 'object' && !Array.isArray(input) ? input : {}
    var out = { multiple: Boolean(multiple) }
    if (typeof src.title === 'string') out.title = src.title
    if (Array.isArray(src.filters)) {
      out.filters = src.filters.map(function (item) {
        var row = item && typeof item === 'object' ? item : {}
        return {
          name: String(row.name || ''),
          extensions: Array.isArray(row.extensions)
            ? row.extensions.filter(function (ext) { return typeof ext === 'string' })
            : [],
        }
      })
    }
    return out
  }

  var files = {
    pick: function (options) {
      if (!supports('files.pick')) {
        return Promise.reject(rpcError('E_NOT_SUPPORTED', '当前宿主不支持 files.pick'))
      }
      return rpc('files.pick', { options: normalizeFilePickOptions(options, false) }).then(
        copyPickedFile,
      )
    },
    pickMultiple: function (options) {
      if (!supports('files.pick')) {
        return Promise.reject(rpcError('E_NOT_SUPPORTED', '当前宿主不支持 files.pick'))
      }
      return rpc('files.pickMultiple', { options: normalizeFilePickOptions(options, true) }).then(
        function (result) {
          return (Array.isArray(result) ? result : [])
            .map(copyPickedFile)
            .filter(function (item) { return item !== null })
        },
      )
    },
  }

  function normalizePlaySource(source) {
    var value = source || {}
    if (!value.url) throw rpcError('E_INVALID_ARGUMENT', '缺少 source.url')
    var resolvedUrl = String(value.url)
    try {
      resolvedUrl = new URL(resolvedUrl, document.baseURI).href
    } catch (error) {
      /* 无法解析时交给宿主校验并报错 */
    }
    var subtitles = []
    if (Array.isArray(value.subtitles)) {
      value.subtitles.forEach(function (item) {
        if (!item || typeof item !== 'object') return
        var url = typeof item.url === 'string' ? item.url : ''
        if (!url) return
        var track = { url: url }
        if (typeof item.title === 'string' && item.title) track.title = item.title
        if (typeof item.lang === 'string' && item.lang) track.lang = item.lang
        subtitles.push(track)
      })
    }
    return {
      url: resolvedUrl,
      headers: value.headers || undefined,
      referer: value.referer || undefined,
      userAgent: value.userAgent || undefined,
      title: value.title || undefined,
      decryptKey: typeof value.decryptKey === 'string' ? value.decryptKey : undefined,
      startSec: value.startSec === undefined ? 0 : Number(value.startSec) || 0,
      subtitles: subtitles,
    }
  }

  function normalizePlayOptions(options, dropElement) {
    var out = {}
    if (!options || typeof options !== 'object') return out
    Object.keys(options).forEach(function (key) {
      if (dropElement && key === 'element') return
      out[key] = options[key]
    })
    return out
  }

  function normalizeSurfaceOptions(options) {
    var src = options && typeof options === 'object' ? options : {}
    var out = {}
    if (hasOwnKey(src, 'fit') && src.fit !== undefined) out.fit = String(src.fit)
    if (hasOwnKey(src, 'muted') && src.muted !== undefined) out.muted = Boolean(src.muted)
    if (hasOwnKey(src, 'volume') && src.volume !== undefined) out.volume = Number(src.volume)
    if (hasOwnKey(src, 'autoPause') && src.autoPause !== undefined) {
      out.autoPause = Boolean(src.autoPause)
    }
    if (hasOwnKey(src, 'rate') && src.rate !== undefined) out.rate = Number(src.rate)
    return out
  }

  function ensurePlayerCache() {
    if (!supports('player.cache')) {
      return rpcError('E_NOT_SUPPORTED', '当前宿主不支持 player.cache')
    }
    return null
  }

  function normalizeCacheOptions(options) {
    var src = options && typeof options === 'object' ? options : {}
    var out = {}
    if (hasOwnKey(src, 'ttlSec') && src.ttlSec !== undefined) {
      var ttl = Number(src.ttlSec)
      if (!Number.isFinite(ttl)) {
        throw rpcError('E_INVALID_ARGUMENT', 'player.cache ttlSec 必须是数字')
      }
      out.ttlSec = ttl
    }
    if (hasOwnKey(src, 'expiresAt') && src.expiresAt !== undefined) {
      var expiresAt = Number(src.expiresAt)
      if (!Number.isFinite(expiresAt)) {
        throw rpcError('E_INVALID_ARGUMENT', 'player.cache expiresAt 必须是数字')
      }
      out.expiresAt = expiresAt
    }
    return out
  }

  var playerCache = {
    get: function (key) {
      var unsupported = ensurePlayerCache()
      if (unsupported) return Promise.reject(unsupported)
      return rpc('player.cache.get', { key: String(key) }).then(function (result) {
        if (!result || typeof result !== 'object') return null
        return {
          value: result.value,
          savedAt: Number(result.savedAt) || 0,
          expiresAt: Number(result.expiresAt) || 0,
        }
      })
    },
    set: function (key, value, options) {
      var unsupported = ensurePlayerCache()
      if (unsupported) return Promise.reject(unsupported)
      if (value === undefined) {
        return Promise.reject(rpcError('E_INVALID_ARGUMENT', 'player.cache.set 不支持 undefined'))
      }
      var normalizedOptions
      try {
        normalizedOptions = normalizeCacheOptions(options)
      } catch (error) {
        return Promise.reject(error)
      }
      return rpc('player.cache.set', {
        key: String(key),
        value: value,
        options: normalizedOptions,
      }).then(function () {})
    },
    remove: function (key) {
      var unsupported = ensurePlayerCache()
      if (unsupported) return Promise.reject(unsupported)
      return rpc('player.cache.remove', { key: String(key) }).then(function () {})
    },
    clear: function () {
      var unsupported = ensurePlayerCache()
      if (unsupported) return Promise.reject(unsupported)
      return rpc('player.cache.clear', {}).then(function () {})
    },
    keys: function () {
      var unsupported = ensurePlayerCache()
      if (unsupported) return Promise.reject(unsupported)
      return rpc('player.cache.keys', {}).then(function (result) {
        return Array.isArray(result) ? result : []
      })
    },
  }

  var player = {
    play: function (source, options) {
      var normalized
      try {
        normalized = normalizePlaySource(source)
      } catch (error) {
        return Promise.reject(error)
      }
      var element = options && options.element
      if (element !== undefined && element !== null && (typeof element !== 'object' || element.nodeType !== 1)) {
        return Promise.reject(rpcError('E_INVALID_ARGUMENT', 'player.play 的 options.element 必须是 DOM 元素'))
      }
      var payloadOptions = normalizePlayOptions(options, true)
      var rect = null
      if (element) {
        rect = measureElement(element)
        payloadOptions.embedded = true
        payloadOptions.rect = rect
      }
      return rpc('player.play', {
        source: normalized,
        options: payloadOptions,
      }).then(function (result) {
        var tracker = element ? createRectTracker(element, result.handleId, rect) : null
        return createPlayerHandle(result.handleId, result.state || 'opening', tracker)
      })
    },
    prefetch: function (source) {
      var normalized
      try {
        normalized = normalizePlaySource(source)
      } catch (error) {
        return Promise.reject(error)
      }
      return rpc('player.prefetch', { source: normalized }).then(function (result) {
        return Boolean(result && result.started)
      })
    },
    mount: function (element, source, options) {
      if (!supports('player.surface')) {
        return Promise.reject(rpcError('E_NOT_SUPPORTED', '当前宿主不支持 player.surface'))
      }
      if (!element || typeof element !== 'object' || element.nodeType !== 1) {
        return Promise.reject(rpcError('E_INVALID_ARGUMENT', 'player.mount 需要 DOM 元素作为表面槽位'))
      }
      var normalized
      try {
        normalized = normalizePlaySource(source)
      } catch (error) {
        return Promise.reject(error)
      }
      var rect = measureElement(element)
      return rpc('player.mount', {
        source: normalized,
        options: normalizeSurfaceOptions(options || {}),
        rect: rect,
      }).then(function (result) {
        var handleId = result && result.handleId
        var surfaceId = result && result.surfaceId
        if (!handleId || !surfaceId) throw rpcError('E_INTERNAL', '宿主未返回播放器表面 id')
        var tracker = createRectTracker(element, handleId, rect)
        var handle = createPlayerHandle(handleId, result.state || 'opening', tracker)
        var destroyed = false
        function rejectDestroyed() {
          return Promise.reject(rpcError('E_PLAYER', '播放器表面句柄已销毁'))
        }
        function wrap(name) {
          var original = handle[name]
          handle[name] = function () {
            if (destroyed) return rejectDestroyed()
            return original.apply(handle, arguments)
          }
        }
        ;['play', 'pause', 'toggle', 'seek', 'setVolume', 'setMuted', 'setRate', 'stop', 'on'].forEach(wrap)
        handle.setFit = function (fit) {
          if (destroyed) return rejectDestroyed()
          if (fit !== 'contain' && fit !== 'cover') {
            return Promise.reject(rpcError('E_INVALID_ARGUMENT', 'fit 只能是 contain 或 cover'))
          }
          return rpc('player.surface.setFit', { surfaceId: surfaceId, fit: fit }).then(function () {})
        }
        handle.setSource = function (nextSource) {
          if (destroyed) return rejectDestroyed()
          var next
          try {
            next = normalizePlaySource(nextSource)
          } catch (error) {
            return Promise.reject(error)
          }
          return rpc('player.surface.setSource', {
            surfaceId: surfaceId,
            source: next,
          }).then(function () {})
        }
        handle.destroy = function () {
          if (destroyed) return Promise.resolve()
          destroyed = true
          if (tracker) tracker.stop()
          if (typeof cancelFreeze === 'function') cancelFreeze()
          var record = playerHandles.get(handleId)
          if (record) {
            record.listeners.state.clear()
            record.listeners.progress.clear()
            record.listeners.ended.clear()
            record.listeners.error.clear()
            playerHandles.delete(handleId)
          }
          handle.state = 'idle'
          return rpc('player.surface.destroy', { surfaceId: surfaceId }).then(
            function () {},
            function () {},
          )
        }
        return handle
      })
    },
    controls: playerControls,
    tracks: playerTracks,
    cache: playerCache,
  }

  var download = {
    create: function (request) {
      return rpc('download.create', { request: request || {} })
    },
    list: function () {
      return rpc('download.list', {})
    },
    get: function (id) {
      return rpc('download.get', { id: String(id) })
    },
    pause: function (id) {
      return rpc('download.control', { id: String(id), action: 'pause' }).then(function () {})
    },
    resume: function (id) {
      return rpc('download.control', { id: String(id), action: 'resume' }).then(function () {})
    },
    cancel: function (id) {
      return rpc('download.control', { id: String(id), action: 'cancel' }).then(function () {})
    },
    retry: function (id) {
      return rpc('download.control', { id: String(id), action: 'retry' }).then(function () {})
    },
    onChange: function (listener) {
      if (typeof listener !== 'function') throw rpcError('E_INVALID_ARGUMENT', 'listener 必须是函数')
      downloadListeners.add(listener)
      return function () {
        downloadListeners.delete(listener)
      }
    },
  }

  var filters = {
    list: function () {
      return rpc('filters.list', {})
    },
    apply: function (packIds) {
      return rpc('filters.apply', { packIds: Array.isArray(packIds) ? packIds : [] })
    },
    clear: function () {
      return rpc('filters.clear', {})
    },
  }

  var storage = {
    get: function (key) {
      return rpc('storage.get', { key: String(key) }).then(function (result) {
        return result && result.found ? result.value : undefined
      })
    },
    set: function (key, value) {
      if (value === undefined) return Promise.reject(rpcError('E_INVALID_ARGUMENT', 'storage.set 不支持 undefined'))
      return rpc('storage.set', { key: String(key), value: value }).then(function () {})
    },
    remove: function (key) {
      return rpc('storage.remove', { key: String(key) }).then(function () {})
    },
    clear: function () {
      return rpc('storage.clear', {}).then(function () {})
    },
    keys: function () {
      return rpc('storage.keys', {})
    },
  }

  var history = {
    record: function (item) {
      return rpc('history.record', { item: item || {} })
    },
    list: function () {
      return rpc('history.list', {}).then(function (result) {
        return Array.isArray(result) ? result : []
      })
    },
    remove: function (id) {
      return rpc('history.remove', { id: String(id) }).then(function () {})
    },
    clear: function () {
      return rpc('history.clear', {}).then(function () {})
    },
  }

  var favorites = {
    list: function () {
      return rpc('favorites.list', {}).then(function (result) {
        return Array.isArray(result) ? result : []
      })
    },
    add: function (item) {
      return rpc('favorites.add', { item: item || {} })
    },
    remove: function (id) {
      return rpc('favorites.remove', { id: String(id) }).then(function () {})
    },
    check: function (id) {
      return rpc('favorites.check', { id: String(id) }).then(Boolean)
    },
  }

  var auth = {
    /** 打开登录窗口，Promise  resolves { success: boolean }。Cookie 由宿主隔离保存，插件读不到明文。 */
    openLogin: function (options) {
      if (!supports('auth.login')) {
        return Promise.reject(rpcError('E_NOT_SUPPORTED', '当前宿主不支持 auth.login'))
      }
      return rpc('auth.openLogin', { options: options || {} })
    },
    /** 查询是否已登录：resolves { loggedIn: boolean }。 */
    status: function () {
      if (!supports('auth.login')) {
        return Promise.reject(rpcError('E_NOT_SUPPORTED', '当前宿主不支持 auth.login'))
      }
      return rpc('auth.status', {})
    },
    /** 退出登录，清空本插件的 Cookie 容器。 */
    logout: function () {
      if (!supports('auth.login')) {
        return Promise.reject(rpcError('E_NOT_SUPPORTED', '当前宿主不支持 auth.login'))
      }
      return rpc('auth.logout', {}).then(function () {})
    },
  }

  var cryptoImpl = window.__VBOX_CRYPTO_IMPL__ || null
  var crypto = cryptoImpl
    ? Object.freeze({
        Buffer: cryptoImpl.Buffer,
        md5: cryptoImpl.md5,
        sha256: cryptoImpl.sha256,
        sha512: cryptoImpl.sha512,
        sm3: cryptoImpl.sm3,
        aesCbcEncryptNoPad: cryptoImpl.aesCbcEncryptNoPad,
        aesCbcDecryptNoPad: cryptoImpl.aesCbcDecryptNoPad,
        aesEcbEncryptNoPad: cryptoImpl.aesEcbEncryptNoPad,
        aesEcbDecryptNoPad: cryptoImpl.aesEcbDecryptNoPad,
        hmacSha256: cryptoImpl.hmacSha256,
        gzipSync: cryptoImpl.gzipSync,
        gunzipSync: cryptoImpl.gunzipSync,
        randomBytes: cryptoImpl.randomBytes,
        base64Encode: cryptoImpl.base64Encode,
        base64Decode: cryptoImpl.base64Decode,
        hexEncode: cryptoImpl.hexEncode,
        hexDecode: cryptoImpl.hexDecode,
        uuid: cryptoImpl.uuid,
        le32: cryptoImpl.le32,
        parseExactJSON: cryptoImpl.parseExactJSON,
      })
    : null

  function createPosterCard(options) {
    var opts = options || {}
    var doc = document
    var title = opts.title == null ? '' : String(opts.title)
    var coverUrl = opts.cover == null ? '' : String(opts.cover)
    var subtitleSet = opts.subtitle !== undefined && opts.subtitle !== null
    var descriptionSet = opts.description !== undefined && opts.description !== null
    var subtitle = subtitleSet ? String(opts.subtitle) : ''
    var description = descriptionSet ? String(opts.description) : ''
    var disabled = Boolean(opts.disabled)
    var card = doc.createElement('div')
    card.className = 'vbox-poster-card' + (disabled ? ' is-disabled' : '')
    card.setAttribute('role', 'button')
    card.tabIndex = disabled ? -1 : 0
    if (disabled) card.setAttribute('aria-disabled', 'true')
    var ariaLabel = opts.ariaLabel
      ? String(opts.ariaLabel)
      : [title, subtitle, description]
          .filter(function (value) {
            return Boolean(value && value.trim())
          })
          .join('，')
    if (ariaLabel) card.setAttribute('aria-label', ariaLabel)
    if (opts.hint) card.title = String(opts.hint)

    var cover = doc.createElement('span')
    cover.className = 'vbox-poster-card__cover'
    var fallback = doc.createElement('span')
    fallback.className = 'vbox-poster-card__fallback'
    fallback.setAttribute('aria-hidden', 'true')
    fallback.textContent = title.trim().charAt(0) || '影'
    cover.appendChild(fallback)
    if (coverUrl) {
      var img = doc.createElement('img')
      img.className = 'vbox-poster-card__img'
      img.src = coverUrl
      img.alt = opts.alt != null ? String(opts.alt) : title
      img.loading = 'lazy'
      img.decoding = 'async'
      img.draggable = false
      img.addEventListener('error', function () {
        if (img.parentNode) img.parentNode.removeChild(img)
      })
      cover.appendChild(img)
    }

    var badge = opts.badge
    var badgeText = ''
    var badgeRating = false
    if (typeof badge === 'string') {
      badgeText = badge.trim()
    } else if (badge && typeof badge === 'object') {
      badgeText = String(badge.text == null ? '' : badge.text).trim()
      badgeRating = badge.tone === 'rating'
    }
    if (badgeText) {
      var badgeEl = doc.createElement('span')
      badgeEl.className =
        'vbox-poster-card__badge' + (badgeRating ? ' vbox-poster-card__badge--rating' : '')
      badgeEl.textContent = badgeText
      cover.appendChild(badgeEl)
    }

    var actions = Array.isArray(opts.actions)
      ? opts.actions.filter(function (action) {
          return action && (action.label || action.text || action.ariaLabel)
        })
      : []
    if (actions.length) {
      var actionsEl = doc.createElement('span')
      actionsEl.className = 'vbox-poster-card__actions'
      actions.forEach(function (action) {
        var btn = doc.createElement('button')
        btn.type = 'button'
        btn.className = 'vbox-poster-card__action'
        btn.textContent = String(
          action.label != null ? action.label : action.text != null ? action.text : '',
        )
        var actionLabel = action.ariaLabel
          ? String(action.ariaLabel)
          : action.title
            ? String(action.title)
            : btn.textContent
        if (actionLabel) {
          btn.setAttribute('aria-label', actionLabel)
          btn.title = action.title ? String(action.title) : actionLabel
        }
        if (action.disabled) btn.disabled = true
        btn.addEventListener('click', function (event) {
          event.stopPropagation()
          if (action.disabled) return
          if (typeof action.onClick === 'function') action.onClick(event)
        })
        actionsEl.appendChild(btn)
      })
      cover.appendChild(actionsEl)
    }

    var progress = Number(opts.progress)
    if (Number.isFinite(progress) && progress > 0) {
      var pct = Math.max(0, Math.min(100, Math.round(progress)))
      var bar = doc.createElement('span')
      bar.className = 'vbox-poster-card__progress'
      bar.setAttribute('aria-hidden', 'true')
      var fill = doc.createElement('span')
      fill.className = 'vbox-poster-card__progress-fill'
      fill.style.width = pct + '%'
      bar.appendChild(fill)
      cover.appendChild(bar)
    }
    card.appendChild(cover)

    var meta = doc.createElement('span')
    meta.className = 'vbox-poster-card__meta'
    var titleEl = doc.createElement('span')
    titleEl.className = 'vbox-poster-card__title'
    titleEl.textContent = title
    meta.appendChild(titleEl)
    if (subtitleSet) {
      var subtitleEl = doc.createElement('span')
      subtitleEl.className = 'vbox-poster-card__line'
      subtitleEl.textContent = subtitle
      meta.appendChild(subtitleEl)
    }
    if (descriptionSet) {
      var descEl = doc.createElement('span')
      descEl.className = 'vbox-poster-card__line vbox-poster-card__line--desc'
      descEl.textContent = description
      meta.appendChild(descEl)
    }
    card.appendChild(meta)

    function openCard() {
      if (disabled) return
      if (typeof opts.onOpen === 'function') opts.onOpen()
    }
    card.addEventListener('click', openCard)
    card.addEventListener('keydown', function (event) {
      if (event.target !== event.currentTarget) return
      if (event.key === 'Enter' || event.key === ' ') {
        event.preventDefault()
        openCard()
      }
    })
    return card
  }

  var ui = {
    /** VBox SDK UI Kit 版本；样式由宿主随 SDK 以 <style id="vbox-ui-kit"> 注入 */
    kitVersion: '1.3.0',
    /** 创建与 VBox 首页一致的海报卡片 DOM（Vue/React/原生均可直接插入节点） */
    posterCard: createPosterCard,
    toast: function (message, options) {
      fire('ui.toast', { message: String(message), options: options || {} })
    },
    confirm: function (options) {
      return rpc('ui.confirm', { options: options || {} }).then(Boolean)
    },
    copyText: function (text) {
      return rpc('ui.copyText', { text: String(text) }).then(function () {})
    },
    openUrl: function (url) {
      return rpc('ui.openUrl', { url: String(url) }).then(function () {})
    },
  }

  var log = {
    debug: function () {
      report('debug', Array.prototype.slice.call(arguments))
    },
    info: function () {
      report('info', Array.prototype.slice.call(arguments))
    },
    warn: function () {
      report('warn', Array.prototype.slice.call(arguments))
    },
    error: function () {
      report('error', Array.prototype.slice.call(arguments))
    },
  }

  var theme = {
    get mode() {
      return themeMode
    },
    get tokens() {
      var copy = {}
      Object.keys(themeTokens).forEach(function (key) {
        copy[key] = themeTokens[key]
      })
      return Object.freeze(copy)
    },
    onChange: function (listener) {
      if (typeof listener !== 'function') throw rpcError('E_INVALID_ARGUMENT', 'listener 必须是函数')
      themeListeners.add(listener)
      return function () {
        themeListeners.delete(listener)
      }
    },
  }

  function detectWindowKind() {
    try {
      var params = new URLSearchParams(window.location.search || '')
      return params.get('vbox_window') === 'popup' ? 'popup' : 'main'
    } catch (error) {
      return 'main'
    }
  }

  var app = Object.freeze({
    id: boot.pluginId || '',
    name: boot.name || '',
    version: boot.version || '',
    sdkVersion: boot.sdkVersion || '1.12.0',
    hostVersion: boot.hostVersion || '',
    isDev: Boolean(boot.isDev),
    windowKind: detectWindowKind(),
  })

  var system = {
    clock: function () {
      if (!supports('system.clock')) {
        return Promise.reject(rpcError('E_NOT_SUPPORTED', '当前宿主不支持 system.clock'))
      }
      return rpc('system.clock', {})
    },
  }

  function supports(capability) {
    return CAPABILITIES.indexOf(capability) >= 0
  }

  Object.defineProperty(window, 'vbox', {
    value: Object.freeze({
      app: app,
      system: system,
      theme: theme,
      ui: ui,
      log: log,
      net: net,
      crypto: crypto,
      media: media,
      player: player,
      danmaku: danmaku,
      download: download,
      filters: filters,
      storage: storage,
      history: history,
      favorites: favorites,
      auth: auth,
      files: files,
      supports: supports,
    }),
    writable: false,
    configurable: false,
    enumerable: true,
  })

  function getActiveEmbeddedElement() {
    var found = null
    playerHandles.forEach(function (record) {
      if (record.tracker && record.tracker.isActive() && record.tracker.element) {
        found = record.tracker.element
      }
    })
    return found
  }

  function hasActiveEmbeddedPlayer() {
    return getActiveEmbeddedElement() !== null
  }

  /* ---------------- 滚动冻结覆盖层（插件文档内同步跟随滚动） ---------------- */

  var freezeOverlayEl = null
  var freezeImageEl = null
  var freezeOverlayHost = null
  var freezePrevPosition = ''
  var freezePositionChanged = false
  var freezeActive = false
  var freezeSeq = 0
  var freezeElement = null
  var precaptureInFlight = false
  var lastPrecaptureAt = 0
  var freezeFrameCache = typeof WeakMap !== 'undefined' ? new WeakMap() : null

  function hideFreezeOverlay() {
    if (freezeOverlayEl && freezeOverlayEl.parentNode) {
      freezeOverlayEl.parentNode.removeChild(freezeOverlayEl)
    }
    if (freezeOverlayHost && freezePositionChanged) {
      freezeOverlayHost.style.position = freezePrevPosition
    }
    freezeOverlayEl = null
    freezeImageEl = null
    freezeOverlayHost = null
    freezePositionChanged = false
    freezePrevPosition = ''
  }

  function attachFreezeOverlay(element) {
    if (
      freezeOverlayEl &&
      freezeOverlayHost === element &&
      element.contains(freezeOverlayEl)
    ) {
      return
    }
    hideFreezeOverlay()
    if (!element || !element.isConnected) return
    var computed = window.getComputedStyle(element)
    if (computed.position === 'static') {
      freezePrevPosition = element.style.position
      element.style.position = 'relative'
      freezePositionChanged = true
    }
    var wrap = document.createElement('div')
    wrap.setAttribute('aria-hidden', 'true')
    wrap.style.cssText =
      'position:absolute;left:0;top:0;right:0;bottom:0;z-index:0;overflow:hidden;' +
      'pointer-events:none;background:#000;border-radius:inherit;'
    var img = document.createElement('img')
    img.alt = ''
    img.draggable = false
    img.style.cssText =
      'display:none;width:100%;height:100%;object-fit:contain;background:#000;' +
      'pointer-events:none;user-select:none;-webkit-user-drag:none;'
    wrap.appendChild(img)
    element.appendChild(wrap)
    freezeOverlayEl = wrap
    freezeImageEl = img
    freezeOverlayHost = element
  }

  function setFreezeImage(dataUrl) {
    if (!freezeImageEl) return
    if (dataUrl) {
      freezeImageEl.src = dataUrl
      freezeImageEl.style.display = 'block'
    } else {
      freezeImageEl.style.display = 'none'
    }
  }

  function showFreezeOverlay(element, dataUrl) {
    attachFreezeOverlay(element)
    if (!freezeOverlayEl) return
    freezeOverlayEl.style.display = 'block'
    setFreezeImage(dataUrl || '')
  }

  function cancelFreeze() {
    freezeSeq += 1
    freezeActive = false
    freezeElement = null
    hideFreezeOverlay()
  }

  function onFrameResult(element, result) {
    if (!result || !result.dataUrl) return
    if (freezeFrameCache) freezeFrameCache.set(element, result.dataUrl)
    if (freezeActive && freezeElement === element) {
      var hasImage = freezeImageEl && freezeImageEl.style.display === 'block'
      if (!hasImage) showFreezeOverlay(element, result.dataUrl)
    }
  }

  function beginScrollFreeze() {
    var element = getActiveEmbeddedElement()
    if (!element) return
    var seq = ++freezeSeq
    freezeActive = true
    freezeElement = element
    var cached = freezeFrameCache ? freezeFrameCache.get(element) : ''
    // 已有预抓帧时立刻同步覆盖；没有则等首个帧返回再显示，避免先闪一块黑底。
    if (cached) showFreezeOverlay(element, cached)
    rpc('player.scroll', { phase: 'start' })
      .then(function (result) {
        if (!freezeActive || seq !== freezeSeq || freezeElement !== element) return
        onFrameResult(element, result)
      })
      .catch(function () {})
  }

  function precaptureFrame() {
    if (freezeActive || precaptureInFlight) return
    var element = getActiveEmbeddedElement()
    if (!element) return
    var now = Date.now()
    if (now - lastPrecaptureAt < 350) return
    lastPrecaptureAt = now
    precaptureInFlight = true
    rpc('player.scroll', { phase: 'precapture' })
      .then(function (result) {
        precaptureInFlight = false
        onFrameResult(element, result)
      })
      .catch(function () {
        precaptureInFlight = false
      })
  }

  function endScrollFreeze() {
    if (!freezeActive) return
    var seq = freezeSeq
    var element = freezeElement
    var params = { phase: 'end' }
    if (element && element.isConnected) {
      try {
        params.rect = measureElement(element)
      } catch (error) {
        /* 元素已失效时由宿主用最后上报矩形恢复 */
      }
    }
    var finish = function () {
      if (seq !== freezeSeq) return
      freezeActive = false
      freezeElement = null
      hideFreezeOverlay()
    }
    rpc('player.scroll', params).then(finish, finish)
  }

  // 滚动降级：滚动开始先在插件页内同步覆盖冻结帧，宿主隐藏 mpv 并返回截图；
  // 停止滚动后由宿主按最新洞位置恢复，再移除覆盖层。
  function isScrollFreezeIgnored(event) {
    var target = event && event.target
    if (target && target.nodeType === 1 && typeof target.closest === 'function') {
      if (target.closest('[data-vbox-scroll-ignore]')) return true
    }
    // 底层判断：只有会改变当前嵌入视频元素位置/可见性的滚动才需要冻结降级。
    // 评论抽屉、弹层等与视频洞无关的局部滚动容器不应暂停/隐藏视频。
    var element = getActiveEmbeddedElement()
    if (!element) return true
    if (!target || target.nodeType !== 1) return false
    if (target === document.documentElement || target === document.body) return false
    if (typeof target.contains === 'function') {
      // 滚动容器是当前视频元素的祖先（推荐流整页滚动）才相关；
      // 与视频并列/覆盖的滚动列表不包含该元素，直接忽略。
      return !target.contains(element)
    }
    return false
  }

  var scrollEndTimer = null
  function onDocumentScroll(event) {
    if (!hasActiveEmbeddedPlayer()) return
    // 局部横向滚动等明确标记的容器不触发视频表面冻结降级，避免背景视频闪烁
    if (isScrollFreezeIgnored(event)) return
    if (scrollEndTimer === null) {
      beginScrollFreeze()
    } else {
      window.clearTimeout(scrollEndTimer)
      scrollEndTimer = null
    }
    scrollEndTimer = window.setTimeout(function () {
      scrollEndTimer = null
      endScrollFreeze()
    }, 80)
  }
  window.addEventListener('scroll', onDocumentScroll, true)

  // Page unload / iframe reload: release host-side controls and overlay handles
  // owned by this document. The new document may mount its own before load fires.
  window.addEventListener('pagehide', function () {
    controlsHandles.forEach(function (_record, controlsId) {
      rpc('player.controls.destroy', { controlsId: controlsId }).catch(function () {})
    })
    controlsHandles.clear()
    unbindControlsActivity()
    controlsVisibilityListeners.clear()
    danmakuHandles.forEach(function (danmakuId) {
      rpc('danmaku.destroy', { danmakuId: danmakuId }).catch(function () {})
    })
    danmakuHandles.clear()
  })

  // 滚动前兆时预抓一帧：拖拽 pointerdown / 滚轮 wheel / 触摸 / 翻页键盘。
  // 真正开始滚动时就能立刻用当前帧覆盖，不需要先闪黑底等截图。
  function onScrollHint(event) {
    // data-vbox-scroll-ignore 容器内的滚动不会触发冻结帧降级，无需预抓帧
    if (isScrollFreezeIgnored(event)) return
    if (event.type === 'keydown') {
      var key = event.key || ''
      if (
        ['ArrowUp', 'ArrowDown', 'PageUp', 'PageDown', 'Home', 'End', ' '].indexOf(key) < 0
      ) {
        return
      }
    }
    precaptureFrame()
  }
  window.addEventListener('pointerdown', onScrollHint, { capture: true, passive: true })
  window.addEventListener('wheel', onScrollHint, { capture: true, passive: true })
  window.addEventListener('touchstart', onScrollHint, { capture: true, passive: true })
  window.addEventListener('touchmove', onScrollHint, { capture: true, passive: true })
  window.addEventListener('keydown', onScrollHint, true)

  postToHost({ source: 'vbox-plugin', type: 'ready' })
})()
