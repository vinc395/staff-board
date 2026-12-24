import SwiftUI
import UIKit
import WebKit

/// The boards: the server's own pages, over the whole screen.
struct Board: View {
    let office: Office
    @ObservedObject private var desk = Desk.shared
    @State private var trouble: String?
    @State private var tries = 0
    @State private var loading = true

    var body: some View {
        ZStack {
            Pages(office: office, link: $desk.link, trouble: $trouble, loading: $loading, tries: tries).opacity(trouble == nil ? 1 : 0)
            if loading && trouble == nil { ProgressView().controlSize(.large) }
            if let trouble {
                VStack(spacing: 14) {
                    Text("Staff Board can't be reached").font(.title3.weight(.semibold))
                    Text(trouble).foregroundStyle(.secondary).multilineTextAlignment(.center)
                    Text(office.origin).font(.footnote).foregroundStyle(.secondary)
                    Button("Try again") { self.trouble = nil; loading = true; tries += 1 }.buttonStyle(.borderedProminent)
                    Button("Another address") { desk.connecting = true }
                }
                .frame(maxWidth: 420).padding(24)
            }
        }
    }
}

struct Pages: UIViewRepresentable {
    let office: Office
    @Binding var link: String?
    @Binding var trouble: String?
    @Binding var loading: Bool
    let tries: Int

    func makeCoordinator() -> Keeper { Keeper(self) }

    func makeUIView(context: Context) -> WKWebView {
        let how = WKWebViewConfiguration()
        how.applicationNameForUserAgent = "StaffBoard/" + (Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0")
        how.allowsInlineMediaPlayback = true
        // (Weak: the page's messages mustn't keep the page alive.)
        how.userContentController.add(Bridge(context.coordinator), name: "staffBoard")
        let web = WKWebView(frame: .zero, configuration: how)
        web.navigationDelegate = context.coordinator
        web.uiDelegate = context.coordinator
        web.allowsBackForwardNavigationGestures = true
        web.isOpaque = false
        web.backgroundColor = .clear
        web.scrollView.contentInsetAdjustmentBehavior = .never
        context.coordinator.web = web
        let first = link
        web.load(Pages.ask(office.page(first ?? "/")))
        if first != nil { DispatchQueue.main.async { link = nil } }
        return web
    }

    func updateUIView(_ web: WKWebView, context: Context) {
        context.coordinator.pages = self
        if let to = link {
            context.coordinator.show(to)
            DispatchQueue.main.async { link = nil }
        }
        if context.coordinator.tries != tries {
            context.coordinator.tries = tries
            web.load(Pages.ask(office.has(web.url) ? web.url! : office.page("/")))
        }
    }

    /// (Without an answer for a quarter of a minute, it says so, instead of a minute of nothing.)
    static func ask(_ url: URL) -> URLRequest { URLRequest(url: url, timeoutInterval: 15) }

    static func dismantleUIView(_ web: WKWebView, coordinator: Keeper) {
        web.configuration.userContentController.removeScriptMessageHandler(forName: "staffBoard")
    }
}

final class Bridge: NSObject, WKScriptMessageHandler {
    weak var keeper: Keeper?
    init(_ keeper: Keeper) { self.keeper = keeper }
    func userContentController(_ all: WKUserContentController, didReceive message: WKScriptMessage) { keeper?.said(message) }
}

@MainActor
final class Keeper: NSObject, WKNavigationDelegate, WKUIDelegate, WKDownloadDelegate {
    var pages: Pages
    var tries = 0
    weak var web: WKWebView?
    /// The server at the address showed another certificate.
    private var refused = false
    private var files: [ObjectIdentifier: URL] = [:]
    private var ended = Date.distantPast

    init(_ pages: Pages) { self.pages = pages }

    /// A pressed notification: the page goes there by itself, so what is typed on it isn't lost.
    func show(_ link: String) {
        guard let web else { return }
        let load = { [pages] in _ = web.load(Pages.ask(pages.office.page(link))) }
        guard pages.trouble == nil, !pages.loading, pages.office.has(web.url) else { return load() }
        let parts = link.components(separatedBy: "?n=")
        web.callAsyncJavaScript("if (!(window.SB && SB.S && SB.S.me)) return false; if (n) SB.read(n); SB.follow(to); return true;", arguments: ["to": parts[0], "n": parts.count > 1 ? Int(parts[1]) ?? 0 : 0], in: nil, in: .page) { done in
            if case .success(let yes) = done, yes as? Bool == true { return }
            load()
        }
    }

    // MARK: what the page asks of the device

    func said(_ message: WKScriptMessage) {
        // Only this server's own page is listened to.
        guard message.frameInfo.isMainFrame, pages.office.has(message.frameInfo.request.url), let m = message.body as? [String: Any] else { return }
        switch m["cmd"] as? String {
        case "notify":
            Desk.shared.notify { [weak self] token, trouble in
                var answer: [String: String] = ["name": UIDevice.current.model]
                if let token { answer["token"] = token }
                if let trouble { answer["error"] = trouble }
                self?.web?.callAsyncJavaScript("window.staffBoardToken && window.staffBoardToken(a)", arguments: ["a": answer], in: nil, in: .page)
            }
        case "dark":
            let on = m["on"] as? Bool ?? false
            UserDefaults.standard.set(on, forKey: "dark")
            let auto = m["auto"] as? Bool ?? false
            UserDefaults.standard.set(auto, forKey: "auto")
            if Desk.shared.auto != auto { Desk.shared.auto = auto }
            if Desk.shared.dark != on { Desk.shared.dark = on }
        case "unread":
            Desk.shared.unread(m["n"] as? Int ?? 0)
        case "connect":
            Desk.shared.connecting = true
        default:
            break
        }
    }

    // MARK: where pages may go

    func webView(_ web: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void) {
        guard let url = action.request.url else { return decisionHandler(.cancel) }
        if pages.office.has(url) { return decisionHandler(action.shouldPerformDownload || url.path.hasPrefix("/files/") ? .download : .allow) }
        if url.scheme == "about" || (url.scheme == "blob" && action.targetFrame?.isMainFrame != true) { return decisionHandler(.allow) }
        // Other websites open in the browser, not in here.
        if ["https", "http", "mailto", "tel"].contains(url.scheme ?? "") { UIApplication.shared.open(url) }
        decisionHandler(.cancel)
    }

    func webView(_ web: WKWebView, decidePolicyFor response: WKNavigationResponse, decisionHandler: @escaping @MainActor (WKNavigationResponsePolicy) -> Void) {
        // Cloudflare answers by itself while the server is off.
        if response.isForMainFrame, let status = (response.response as? HTTPURLResponse)?.statusCode, status >= 500 {
            pages.trouble = "The address answers, but the server behind it doesn't. Is the computer it runs on switched on?"
            return decisionHandler(.cancel)
        }
        decisionHandler(response.canShowMIMEType && response.response.url?.path != "/app/android" ? .allow : .download)
    }

    func webView(_ web: WKWebView, createWebViewWith configuration: WKWebViewConfiguration, for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
        // A link that wants a new window: here, or in the browser (decidePolicyFor sees to it).
        web.load(action.request)
        return nil
    }

    func webView(_ web: WKWebView, didReceive challenge: URLAuthenticationChallenge, completionHandler: @escaping @MainActor (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        let (how, with) = pages.office.answer(challenge)
        refused = how == .cancelAuthenticationChallenge
        completionHandler(how, with)
    }

    func webView(_ web: WKWebView, didCommit navigation: WKNavigation!) {
        if pages.loading { pages.loading = false }
    }

    func webView(_ web: WKWebView, didFinish navigation: WKNavigation!) {
        if pages.trouble != nil { pages.trouble = nil }
    }

    func webView(_ web: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
        let e = error as NSError
        // (A download, or a link pressed twice, isn't trouble.)
        if (e.code == NSURLErrorCancelled && !refused) || e.domain == "WebKitErrorDomain" { return }
        if refused || (NSURLErrorServerCertificateNotYetValid...NSURLErrorSecureConnectionFailed).contains(e.code) {
            pages.trouble = "Something at this address shows another certificate than your team's server. Nothing was sent to it. If the server was set up anew, connect again with its new code."
        } else {
            pages.trouble = "Is this device on the internet, or in the office's Wi-Fi?"
        }
    }

    func webViewWebContentProcessDidTerminate(_ web: WKWebView) {
        // (iOS needed the memory. Twice at once: not again and again by itself.)
        if Date().timeIntervalSince(ended) < 10 { pages.trouble = "The page stopped twice. Close some other apps, then try again." } else { web.reload() }
        ended = Date()
    }

    // MARK: files

    func webView(_ web: WKWebView, navigationAction: WKNavigationAction, didBecome download: WKDownload) { download.delegate = self }
    func webView(_ web: WKWebView, navigationResponse: WKNavigationResponse, didBecome download: WKDownload) { download.delegate = self }

    func download(_ download: WKDownload, decideDestinationUsing response: URLResponse, suggestedFilename name: String, completionHandler: @escaping @MainActor (URL?) -> Void) {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let to = folder.appendingPathComponent(name)
        files[ObjectIdentifier(download)] = to
        completionHandler(to)
    }

    func download(_ download: WKDownload, didReceive challenge: URLAuthenticationChallenge, completionHandler: @escaping @MainActor (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        let (how, with) = pages.office.answer(challenge)
        completionHandler(how, with)
    }

    /// Opened, kept in Files or sent on: as the person likes.
    func downloadDidFinish(_ download: WKDownload) {
        guard let file = files.removeValue(forKey: ObjectIdentifier(download)), let web, var over = web.window?.rootViewController else { return }
        while let next = over.presentedViewController { over = next }
        let sheet = UIActivityViewController(activityItems: [file], applicationActivities: nil)
        sheet.popoverPresentationController?.sourceView = web
        sheet.popoverPresentationController?.sourceRect = CGRect(x: web.bounds.midX, y: web.bounds.midY, width: 1, height: 1)
        over.present(sheet, animated: true)
    }

    func download(_ download: WKDownload, didFailWithError error: Error, resumeData: Data?) { files.removeValue(forKey: ObjectIdentifier(download)) }
}
