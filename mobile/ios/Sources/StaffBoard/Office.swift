import CommonCrypto
import Foundation
import Security

/// Something to tell the person who connects.
struct Trouble: LocalizedError {
    let words: String
    init(_ words: String) { self.words = words }
    var errorDescription: String? { words }
}

/// The team's server, and how this device knows it is really that one.
///
/// Over the internet (a Cloudflare Tunnel) it has a certificate every device knows. In the office it
/// has one of its own: its connection code, typed once, says which certificate that is, and from then
/// on only that one is trusted. The same way the program does it on other computers (tls.rs) and the
/// Android app (Office.java).
struct Office: Codable, Equatable {
    static let usualPort = 8773
    private static let plain = Array("ABCDEFGHJKLMNPQRSTUVWXYZ23456789")
    private static let kept = "office"

    let host: String
    let port: Int
    /// The office's own certificate authority (DER); none for an address on the internet.
    let authority: Data?

    var origin: String { "https://" + (host.contains(":") ? "[\(host)]" : host) + (port == 443 ? "" : ":\(port)") }

    /// A page of this server.
    func page(_ path: String) -> URL { URL(string: origin + path) ?? URL(string: origin)! }

    func has(_ url: URL?) -> Bool {
        guard let url, url.scheme == "https", url.user == nil, let h = url.host else { return false }
        return h.trimmingCharacters(in: CharacterSet(charactersIn: "[]")).lowercased() == host && (url.port ?? 443) == port
    }

    // MARK: kept on the device

    static func load() -> Office? {
        UserDefaults.standard.data(forKey: kept).flatMap { try? JSONDecoder().decode(Office.self, from: $0) }
    }

    func keep() {
        if let d = try? JSONEncoder().encode(self) { UserDefaults.standard.set(d, forKey: Office.kept) }
    }

    // MARK: meeting it

    /// Name and port of a typed address; whatever is around them (https://, a path) is left out.
    static func typed(_ address: String, usual: Int) throws -> (String, Int) {
        var a = address.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if let r = a.range(of: "^[a-z]+://", options: .regularExpression) { a.removeSubrange(r) }
        if let r = a.range(of: "[/?#].*$", options: .regularExpression) { a.removeSubrange(r) }
        var host = a, port: Int? = usual
        let fits: Bool
        if a.hasPrefix("["), let end = a.firstIndex(of: "]") {
            host = String(a[a.index(after: a.startIndex)..<end])
            let rest = a[a.index(after: end)...]
            if rest.hasPrefix(":") { port = Int(rest.dropFirst()) } else if !rest.isEmpty { port = nil }
            fits = host.range(of: "^[0-9a-f:.]+$", options: .regularExpression) != nil
        } else {
            if let colon = a.lastIndex(of: ":") {
                host = String(a[..<colon])
                port = Int(a[a.index(after: colon)...])
            }
            fits = host.range(of: "^[a-z0-9]([a-z0-9.-]*[a-z0-9])?$", options: .regularExpression) != nil
        }
        guard fits, let p = port, (1...65535).contains(p) else {
            throw Trouble("Type the address as you were given it, for example board.example.com or 192.168.1.20.")
        }
        return (host, p)
    }

    static func typedCode(_ code: String) -> String? {
        let c = code.uppercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber) }
        return c.count == 12 && c.allSatisfy { plain.contains($0) } ? c : nil
    }

    private static func inside(_ host: String) -> Bool {
        !host.contains(".") || host.hasSuffix(".local")
            || host.range(of: "^(10\\.|192\\.168\\.|172\\.(1[6-9]|2[0-9]|3[01])\\.|169\\.254\\.|127\\.)[0-9.]+$", options: .regularExpression) != nil
    }

    /// Find the server at a typed address and make sure it is one.
    static func meet(_ address: String, code: String) async throws -> Office {
        guard !address.trimmingCharacters(in: .whitespaces).isEmpty else { throw Trouble("Type the address first.") }
        let office = !code.trimmingCharacters(in: .whitespaces).isEmpty
        let (host, port) = try typed(address, usual: office ? usualPort : 443)
        if !office && inside(host) {
            throw Trouble("This is an address in the office. Type its connection code too: it is beside the address, under Settings, Other computers.")
        }
        var authority: Data?
        if office {
            guard let wanted = typedCode(code) else { throw Trouble("The connection code has twelve letters and digits, like ABCD-EFGH-2345.") }
            authority = try await byCode(host, port, wanted)
        }
        let o = Office(host: host, port: port, authority: authority)
        do {
            let session = URLSession(configuration: Office.patient, delegate: Trusting(o), delegateQueue: nil)
            defer { session.finishTasksAndInvalidate() }
            var ask = URLRequest(url: o.page("/hello"))
            ask.timeoutInterval = 12
            let (body, answer) = try await session.data(for: ask)
            guard (answer as? HTTPURLResponse)?.statusCode == 200, String(decoding: body.prefix(4096), as: UTF8.self).contains("staff-board-main-copy") else {
                throw Trouble("Something answers at this address, but it isn't Staff Board" + (office ? "." : ", or access from outside is turned off there."))
            }
        } catch let e as Trouble {
            throw e
        } catch {
            throw Trouble("Nothing answers at \(o.origin). Is the address right, and is this device " + (office ? "in the office's Wi-Fi?" : "on the internet?"))
        }
        return o
    }

    /// The first time, iOS asks the person whether this app may use the local network, and says "no
    /// connection" until they answered: wait for that, half a minute at most.
    private static var patient: URLSessionConfiguration {
        let c = URLSessionConfiguration.ephemeral
        c.waitsForConnectivity = true
        c.timeoutIntervalForResource = 30
        return c
    }

    /// Sign out here, before this device goes to another server. No answer: then it finds out by itself.
    func leave(_ cookies: [HTTPCookie], device: String?) async {
        let mine = cookies.filter { $0.domain.trimmingCharacters(in: CharacterSet(charactersIn: ".[]")).lowercased() == host }
        guard !mine.isEmpty else { return }
        let session = URLSession(configuration: .ephemeral, delegate: Trusting(self), delegateQueue: nil)
        defer { session.finishTasksAndInvalidate() }
        var ask = URLRequest(url: page("/api/logout"), timeoutInterval: 5)
        ask.httpMethod = "POST"
        ask.httpShouldHandleCookies = false
        ask.setValue(mine.map { "\($0.name)=\($0.value)" }.joined(separator: "; "), forHTTPHeaderField: "Cookie")
        ask.setValue(origin, forHTTPHeaderField: "Origin")
        ask.setValue("application/json", forHTTPHeaderField: "Content-Type")
        ask.httpBody = try? JSONSerialization.data(withJSONObject: device.map { ["device": $0] } ?? [:])
        _ = try? await session.data(for: ask)
    }

    /// Take a look at the certificates a server shows, send nothing, and find the one with this code.
    private static func byCode(_ host: String, _ port: Int, _ wanted: String) async throws -> Data {
        let looking = Looking()
        let session = URLSession(configuration: patient, delegate: looking, delegateQueue: nil)
        defer { session.finishTasksAndInvalidate() }
        var ask = URLRequest(url: Office(host: host, port: port, authority: nil).page("/hello"))
        ask.timeoutInterval = 12
        _ = try? await session.data(for: ask)
        let seen = looking.seen
        guard !seen.isEmpty else {
            throw Trouble("Nothing answers at \(host), port \(port). Is this device in the office's Wi-Fi, may Staff Board use the local network (Settings, Privacy), and is the server on?")
        }
        let found = await Task.detached { seen.first { Office.code(of: $0) == wanted } }.value
        guard let found else {
            throw Trouble("The code doesn't belong to the server at this address. Check both, and ask whoever looks after Staff Board when they are right: then something else is answering there.")
        }
        return found
    }

    /// The connection code of a certificate, without its dashes: PBKDF2, as tls.rs works it out.
    static func code(of der: Data) -> String {
        let salt = Array("staff-board connection code".utf8)
        var out = [UInt8](repeating: 0, count: 8)
        let status = der.withUnsafeBytes { (password: UnsafeRawBufferPointer) -> Int32 in
            CCKeyDerivationPBKDF(CCPBKDFAlgorithm(kCCPBKDF2), password.bindMemory(to: CChar.self).baseAddress, der.count, salt, salt.count, CCPseudoRandomAlgorithm(kCCPRFHmacAlgSHA256), 100_000, &out, 8)
        }
        guard status == Int32(kCCSuccess) else { return "" }
        let bits = out.reduce(UInt64(0)) { $0 << 8 | UInt64($1) }
        return String((0..<12).map { plain[Int(bits >> UInt64(59 - 5 * $0) & 31)] })
    }

    // MARK: trusting it

    /// The answer to a server that shows its certificate: Apple's own check for an address on the
    /// internet; in the office, only what the office's authority signed.
    func answer(_ challenge: URLAuthenticationChallenge) -> (URLSession.AuthChallengeDisposition, URLCredential?) {
        guard challenge.protectionSpace.authenticationMethod == NSURLAuthenticationMethodServerTrust, let authority else { return (.performDefaultHandling, nil) }
        guard challenge.protectionSpace.port == port, let trust = challenge.protectionSpace.serverTrust, let own = SecCertificateCreateWithData(nil, authority as CFData) else { return (.cancelAuthenticationChallenge, nil) }
        // (It is known by its authority, which signs for nobody else: whichever of its addresses was typed.)
        SecTrustSetPolicies(trust, SecPolicyCreateBasicX509())
        SecTrustSetAnchorCertificates(trust, [own] as CFArray)
        SecTrustSetAnchorCertificatesOnly(trust, true)
        return SecTrustEvaluateWithError(trust, nil) ? (.useCredential, URLCredential(trust: trust)) : (.cancelAuthenticationChallenge, nil)
    }
}

private final class Trusting: NSObject, URLSessionDelegate, @unchecked Sendable {
    let office: Office
    init(_ office: Office) { self.office = office }

    func urlSession(_ session: URLSession, didReceive challenge: URLAuthenticationChallenge, completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        let (how, with) = office.answer(challenge)
        completionHandler(how, with)
    }
}

/// For the first contact: takes note of the certificates and stops there.
private final class Looking: NSObject, URLSessionDelegate, @unchecked Sendable {
    private let lock = NSLock()
    private var all: [Data] = []
    var seen: [Data] { lock.lock(); defer { lock.unlock() }; return all }

    func urlSession(_ session: URLSession, didReceive challenge: URLAuthenticationChallenge, completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        if let trust = challenge.protectionSpace.serverTrust {
            // (Asking puts the chain together; whether Apple trusts it doesn't matter here.)
            _ = SecTrustEvaluateWithError(trust, nil)
            let chain = (SecTrustCopyCertificateChain(trust) as? [SecCertificate]) ?? []
            lock.lock()
            all += chain.map { SecCertificateCopyData($0) as Data }
            lock.unlock()
        }
        completionHandler(.cancelAuthenticationChallenge, nil)
    }
}
