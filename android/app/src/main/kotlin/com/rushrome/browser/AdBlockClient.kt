package com.rushrome.browser

import android.graphics.Bitmap
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import org.json.JSONObject
import java.io.ByteArrayInputStream
import java.io.File

/**
 * Wraps wry's WebViewClient and answers requests to ad and tracker domains
 * (assets/blocklist.txt, the same list the desktop builds use) with an empty
 * 403, when another site loads them. The on/off switch and the sites where ads
 * are allowed come from settings.json, which the Rust side writes.
 */
class AdBlockClient(private val inner: WebViewClient, private val dataDir: File, domains: List<String>) : WebViewClient() {
    private val domains = domains.toHashSet()
    @Volatile private var pageHost = ""
    @Volatile private var enabled = true
    @Volatile private var allow: Set<String> = emptySet()
    private var settingsStamp = -1L

    /** Re-reads settings.json if it changed; true when it did. */
    private fun reloadSettings(): Boolean {
        val f = File(dataDir, "settings.json")
        val stamp = f.lastModified()
        if (stamp == settingsStamp) return false
        val first = settingsStamp == -1L
        settingsStamp = stamp
        try {
            val json = JSONObject(f.readText())
            enabled = json.optBoolean("adblock", true)
            val list = json.optJSONArray("adblock_allow")
            allow = (0 until (list?.length() ?: 0)).map { list!!.getString(it) }.toSet()
        } catch (e: Exception) {
            enabled = true; allow = emptySet()
        }
        return !first
    }

    /** The listed domain `host` belongs to, if any. */
    private fun listed(host: String): String? {
        var h = host.lowercase()
        while (true) {
            if (h in domains) return h
            val dot = h.indexOf('.')
            if (dot < 0) return null
            h = h.substring(dot + 1)
        }
    }

    private fun under(host: String, domain: String) = host == domain || host.endsWith(".$domain")

    private fun blocked(request: WebResourceRequest): Boolean {
        val host = request.url.host ?: return false
        if (request.isForMainFrame) { pageHost = host.lowercase(); return false }
        synchronized(this) { reloadSettings() }
        if (!enabled) return false
        val domain = listed(host) ?: return false
        val page = pageHost
        return !under(page, domain) && allow.none { under(page, it) }
    }

    override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest): WebResourceResponse? {
        if (blocked(request)) {
            return WebResourceResponse("text/plain", "utf-8", 403, "Blocked", emptyMap(), ByteArrayInputStream(ByteArray(0)))
        }
        return inner.shouldInterceptRequest(view, request)
    }

    // Everything else goes to wry's client unchanged.
    override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest) = inner.shouldOverrideUrlLoading(view, request)
    override fun onPageStarted(view: WebView, url: String, favicon: Bitmap?) {
        android.net.Uri.parse(url).host?.let { pageHost = it.lowercase() }
        // Scripts already in the memory cache never reach shouldInterceptRequest,
        // so when the ad settings change (say, ads blocked again on this site)
        // drop that cache, or the reload would still run them.
        if (synchronized(this) { reloadSettings() }) view.clearCache(false)
        inner.onPageStarted(view, url, favicon)
    }
    override fun onPageFinished(view: WebView, url: String) = inner.onPageFinished(view, url)
    override fun doUpdateVisitedHistory(view: WebView, url: String, isReload: Boolean) = inner.doUpdateVisitedHistory(view, url, isReload)
    override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) = inner.onReceivedError(view, request, error)
    override fun onReceivedHttpError(view: WebView, request: WebResourceRequest, errorResponse: WebResourceResponse) = inner.onReceivedHttpError(view, request, errorResponse)
    override fun onRenderProcessGone(view: WebView, detail: android.webkit.RenderProcessGoneDetail) = inner.onRenderProcessGone(view, detail)
}
