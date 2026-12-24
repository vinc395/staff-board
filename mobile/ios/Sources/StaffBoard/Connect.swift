import SwiftUI

/// The first time, and for another server: where is it?
struct Connect: View {
    @ObservedObject private var desk = Desk.shared
    @State private var address = ""
    @State private var code = ""
    @State private var trouble: String?
    @State private var busy = false
    @FocusState private var at: Field?
    private enum Field { case address, code }

    var body: some View {
        GeometryReader { room in
            ScrollView {
                VStack(alignment: .leading, spacing: 16) {
                    Text("Connect to your team").font(.title2.weight(.semibold))
                    Text("Whoever looks after Staff Board has the address. In the office it comes with a connection code, both under Settings, Other computers.").foregroundStyle(.secondary)
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Address").font(.subheadline.weight(.medium))
                        TextField("board.example.com or 192.168.1.20", text: $address)
                            .textContentType(.URL).keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                            .submitLabel(.next).focused($at, equals: .address).onSubmit { at = .code }
                            .accessibilityLabel("Address")
                    }
                    VStack(alignment: .leading, spacing: 6) {
                        Text("Connection code").font(.subheadline.weight(.medium))
                        TextField("Only for an address in the office", text: $code)
                            .textInputAutocapitalization(.characters).autocorrectionDisabled()
                            .submitLabel(.go).focused($at, equals: .code).onSubmit(go)
                            .accessibilityLabel("Connection code")
                    }
                    if let trouble { Text(trouble).foregroundStyle(.red) }
                    Button(action: go) {
                        Text(busy ? "Connecting…" : "Connect").frame(maxWidth: .infinity).padding(.vertical, 6)
                    }
                    .buttonStyle(.borderedProminent).disabled(busy)
                    if desk.office != nil {
                        Button { desk.connecting = false } label: { Text("Back to the boards").frame(maxWidth: .infinity).padding(.vertical, 6) }.buttonStyle(.bordered)
                    }
                }
                .textFieldStyle(.roundedBorder)
                .frame(maxWidth: 440)
                .padding(24)
                .frame(maxWidth: .infinity, minHeight: room.size.height)
            }
        }
        .onAppear(perform: fill)
        .onChange(of: desk.given?.address) { fill() }
    }

    private func fill() {
        if let g = desk.given {
            address = g.address
            code = g.code
            desk.given = nil
        } else if address.isEmpty, let o = desk.office {
            address = String(o.origin.dropFirst("https://".count))
        }
    }

    private func go() {
        guard !busy else { return }
        busy = true
        trouble = nil
        at = nil
        Task { @MainActor in
            do { await desk.use(try await Office.meet(address, code: code)) } catch { trouble = error.localizedDescription }
            busy = false
        }
    }
}
