import SwiftUI
import UIKit
import UserNotifications
import WebKit

@main
struct StaffBoardApp: App {
    @UIApplicationDelegateAdaptor(Delegate.self) private var delegate
    @StateObject private var desk = Desk.shared

    var body: some Scene {
        WindowGroup {
            Group {
                if let office = desk.office, !desk.connecting {
                    Board(office: office).id(office.origin).ignoresSafeArea(.container, edges: .bottom)
                } else {
                    Connect()
                }
            }
            .background(desk.dark ? Color(red: 0.071, green: 0.067, blue: 0.063) : Color(red: 0.965, green: 0.961, blue: 0.949))
            .preferredColorScheme(desk.office == nil || desk.connecting || desk.auto ? nil : (desk.dark ? .dark : .light))
            .tint(Color(red: 0.706, green: 0.204, blue: 0.012))
            .onOpenURL { desk.opened($0) }
        }
    }
}

/// What the app is doing: which server, and what a notification wants to show.
@MainActor
final class Desk: ObservableObject {
    static let shared = Desk()

    @Published var office = Office.load()
    @Published var connecting = false
    /// The page is dark, or light: what is around it follows.
    @Published var dark = UserDefaults.standard.bool(forKey: "dark")
    /// It follows the device: then nothing is forced on it, or it would never see the device change.
    @Published var auto = UserDefaults.standard.object(forKey: "auto") as? Bool ?? true
    /// The path of a pressed notification, until the page has it.
    @Published var link: String?
    /// From a server's QR code: filled in, and the person presses Connect.
    @Published var given: (address: String, code: String)?
    /// Who waits for Apple's address for this device.
    var waiting: ((String?, String?) -> Void)?

    func use(_ o: Office) async {
        // Another server: sign out at the one before, so it stops telling this device, and take nothing along.
        if let before = office, before.origin != o.origin {
            let kept = WKWebsiteDataStore.default()
            await before.leave(await kept.httpCookieStore.allCookies(), device: UserDefaults.standard.string(forKey: "token"))
            await kept.removeData(ofTypes: WKWebsiteDataStore.allWebsiteDataTypes(), modifiedSince: .distantPast)
            UserDefaults.standard.removeObject(forKey: "token")
            unread(0)
        }
        o.keep()
        office = o
        connecting = false
    }

    /// The number on the app's icon, as the page has it; with nothing unread, no old notification stays.
    func unread(_ n: Int) {
        let all = UNUserNotificationCenter.current()
        all.setBadgeCount(max(0, n))
        if n <= 0 { all.removeAllDeliveredNotifications() }
    }

    func opened(_ url: URL) {
        guard url.scheme == "staffboard", url.host == "connect", let parts = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems, let address = parts.first(where: { $0.name == "address" })?.value else { return }
        given = (address, parts.first { $0.name == "code" }?.value ?? "")
        connecting = true
    }

    /// May this app show notifications, and if so, where does Apple bring them? The page gives the answer to the server.
    func notify(_ done: @escaping (String?, String?) -> Void) {
        waiting?(nil, "Asked again.")
        waiting = done
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .badge, .sound]) { yes, _ in
            DispatchQueue.main.async {
                if yes {
                    UIApplication.shared.registerForRemoteNotifications()
                } else {
                    self.answer(nil, "Allow notifications for Staff Board in the Settings app first, then press Turn on again.")
                }
            }
        }
    }

    func answer(_ token: String?, _ trouble: String?) {
        if let token { UserDefaults.standard.set(token, forKey: "token") }
        waiting?(token, trouble)
        waiting = nil
    }
}

final class Delegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    func application(_ application: UIApplication, didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        return true
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken token: Data) {
        Desk.shared.answer(token.map { String(format: "%02x", $0) }.joined(), nil)
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        // (Without the entitlement: the app was built with a free Apple account.)
        Desk.shared.answer(nil, "Apple gave this app no address for notifications. That needs an app built with a paid developer account. Without one, add Staff Board to the Home Screen from Safari: notifications work there.")
    }

    /// While the boards are being looked at, the page shows what is new by itself; a trial is shown.
    func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification, withCompletionHandler done: @escaping (UNNotificationPresentationOptions) -> Void) {
        done(notification.request.content.userInfo["kind"] as? String == "test" ? [.banner, .sound] : [])
    }

    /// A pressed notification: to its card.
    func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse, withCompletionHandler done: @escaping () -> Void) {
        let more = response.notification.request.content.userInfo
        // (A page of this server only.)
        if let link = more["link"] as? String, link.range(of: "^/[A-Za-z0-9_/-]*$", options: .regularExpression) != nil {
            let id = (more["id"] as? NSNumber)?.int64Value ?? 0
            DispatchQueue.main.async { Desk.shared.link = link + (id > 0 ? "?n=\(id)" : "") }
        }
        done()
    }
}
