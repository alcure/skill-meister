import AppKit
import Foundation

struct StatusStats: Decodable {
    let total_skills: Int
    let native_skills: Int
    let on_demand_skills: Int
    let disabled_skills: Int
    let active_catalog_tokens: Int
    let saved_catalog_tokens: Int
    let reclaimable_tokens: Int
    let total_usage_events: Int
    let total_machines: Int
}

struct SkillUse: Decodable {
    let skill_id: String
    let use_count: Int
}

struct RecItem: Decodable {
    let skill_id: String
    let action: String
    let reclaimable_tokens: Int
}

struct GroupItem: Decodable {
    let id: String
    let name: String
    let count: Int
    let enabled: Bool
}

struct StatusPayload: Decodable {
    let lang: String
    let remote_ok: Bool
    let stats: StatusStats
    let top_skills: [SkillUse]
    let top_recommendations: [RecItem]
    let advisor_count: Int
    let groups: [GroupItem]
}

final class AppDelegate: NSObject, NSApplicationDelegate {
    private var statusItem: NSStatusItem!
    private var timer: Timer?
    private var currentStatus: StatusPayload?
    private var isSyncing = false

    private var binPath: String {
        let local = (NSHomeDirectory() as NSString).appendingPathComponent(".local/bin/skill-meister")
        if FileManager.default.isExecutableFile(atPath: local) { return local }
        return "/usr/local/bin/skill-meister"
    }

    private var isPortuguese: Bool {
        if let lang = currentStatus?.lang.lowercased() {
            return lang.hasPrefix("pt")
        }
        return (Locale.preferredLanguages.first ?? "en").lowercased().hasPrefix("pt")
    }

    private func tr(_ en: String, _ pt: String) -> String {
        isPortuguese ? pt : en
    }

    private func fmtTok(_ n: Int) -> String {
        if n >= 1000 {
            return String(format: "%.1fk", Double(n) / 1000.0)
        }
        return "\(n)"
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        if let btn = statusItem.button {
            btn.image = loadStatusIcon()
            btn.imagePosition = .imageLeading
            btn.title = " SM"
            btn.toolTip = "Skill Meister"
        }
        rebuildMenu()
        refresh()
        timer = Timer.scheduledTimer(withTimeInterval: 120.0, repeats: true) { [weak self] _ in
            self?.refresh()
        }
    }

    private func loadStatusIcon() -> NSImage? {
        if let url = Bundle.main.url(forResource: "SkillMeisterMenuBar", withExtension: "png"),
           let img = NSImage(contentsOf: url) {
            img.size = NSSize(width: 18, height: 18)
            img.isTemplate = false
            return img
        }
        if let appIcon = NSApp.applicationIconImage?.copy() as? NSImage {
            appIcon.size = NSSize(width: 18, height: 18)
            appIcon.isTemplate = false
            return appIcon
        }
        return nil
    }

    private func runBinary(args: [String], completion: ((Data, Int32) -> Void)? = nil) {
        let execPath = binPath
        DispatchQueue.global(qos: .utility).async {
            let proc = Process()
            proc.executableURL = URL(fileURLWithPath: execPath)
            proc.arguments = args
            let outPipe = Pipe()
            proc.standardOutput = outPipe
            proc.standardError = FileHandle.nullDevice
            do {
                try proc.run()
                let data = outPipe.fileHandleForReading.readDataToEndOfFile()
                proc.waitUntilExit()
                completion?(data, proc.terminationStatus)
            } catch {
                completion?(Data(), -1)
            }
        }
    }

    @objc private func refresh() {
        runBinary(args: ["status", "--json"]) { [weak self] data, code in
            guard code == 0, let decoded = try? JSONDecoder().decode(StatusPayload.self, from: data) else {
                return
            }
            DispatchQueue.main.async {
                guard let self = self else { return }
                self.currentStatus = decoded
                if let btn = self.statusItem.button {
                    let s = decoded.stats
                    btn.title = " \(s.native_skills) · \(self.fmtTok(s.active_catalog_tokens))"
                    btn.toolTip = self.tr(
                        "Skill Meister: \(s.native_skills) active skills, ~\(self.fmtTok(s.active_catalog_tokens)) prompt tokens",
                        "Skill Meister: \(s.native_skills) skills ativas, ~\(self.fmtTok(s.active_catalog_tokens)) tokens no prompt"
                    )
                }
                self.rebuildMenu()
            }
        }
    }

    private func rebuildMenu() {
        let menu = NSMenu()
        if let st = currentStatus {
            let s = st.stats
            let mode = isSyncing
                ? tr("Syncing...", "Sincronizando...")
                : (st.remote_ok ? "VPS (\(s.total_machines))" : tr("Local", "Local"))
            let header = NSMenuItem(title: "Skill Meister · \(mode)", action: nil, keyEquivalent: "")
            header.isEnabled = false
            menu.addItem(header)

            let skillsLine = NSMenuItem(
                title: tr(
                    "Skills: \(s.native_skills) active · \(s.on_demand_skills) on-demand · \(s.total_skills) total",
                    "Skills: \(s.native_skills) ativas · \(s.on_demand_skills) sob demanda · \(s.total_skills) total"
                ),
                action: nil,
                keyEquivalent: ""
            )
            skillsLine.isEnabled = false
            menu.addItem(skillsLine)

            let tokLine = NSMenuItem(
                title: tr(
                    "Prompt: ~\(fmtTok(s.active_catalog_tokens)) tok (~\(fmtTok(s.saved_catalog_tokens)) saved)",
                    "Prompt: ~\(fmtTok(s.active_catalog_tokens)) tok (~\(fmtTok(s.saved_catalog_tokens)) economizados)"
                ),
                action: nil,
                keyEquivalent: ""
            )
            tokLine.isEnabled = false
            menu.addItem(tokLine)

            let evLine = NSMenuItem(
                title: tr(
                    "Usage events: \(s.total_usage_events)",
                    "Eventos de uso: \(s.total_usage_events)"
                ),
                action: nil,
                keyEquivalent: ""
            )
            evLine.isEnabled = false
            menu.addItem(evLine)

            menu.addItem(.separator())

            if !st.top_skills.isEmpty {
                let topItem = NSMenuItem(title: tr("Most used", "Mais usadas"), action: nil, keyEquivalent: "")
                let sub = NSMenu()
                for sk in st.top_skills.prefix(6) {
                    let row = NSMenuItem(title: "\(sk.skill_id) (\(sk.use_count))", action: #selector(openWeb), keyEquivalent: "")
                    row.target = self
                    sub.addItem(row)
                }
                topItem.submenu = sub
                menu.addItem(topItem)
            }

            let advItem = NSMenuItem(
                title: tr(
                    "Cleanup advisor (\(st.advisor_count))",
                    "Sugestões de limpeza (\(st.advisor_count))"
                ),
                action: nil,
                keyEquivalent: ""
            )
            let advSub = NSMenu()
            if st.top_recommendations.isEmpty {
                let ok = NSMenuItem(title: tr("All active skills look healthy", "Todas as skills ativas estão saudáveis"), action: nil, keyEquivalent: "")
                ok.isEnabled = false
                advSub.addItem(ok)
            } else {
                for r in st.top_recommendations.prefix(5) {
                    let row = NSMenuItem(title: "\(r.skill_id) · ~\(r.reclaimable_tokens) tok", action: #selector(openAdvisor), keyEquivalent: "")
                    row.target = self
                    advSub.addItem(row)
                }
            }
            advItem.submenu = advSub
            menu.addItem(advItem)

            if !st.groups.isEmpty {
                let grpItem = NSMenuItem(title: tr("Groups", "Grupos"), action: nil, keyEquivalent: "")
                let grpSub = NSMenu()
                for g in st.groups {
                    let row = NSMenuItem(title: "\(g.name) (\(g.count))", action: #selector(openGroups), keyEquivalent: "")
                    row.target = self
                    grpSub.addItem(row)
                }
                grpItem.submenu = grpSub
                menu.addItem(grpItem)
            }
        } else {
            let loading = NSMenuItem(title: tr("Skill Meister · Loading...", "Skill Meister · Carregando..."), action: nil, keyEquivalent: "")
            loading.isEnabled = false
            menu.addItem(loading)
        }

        menu.addItem(.separator())

        let webItem = NSMenuItem(title: tr("Open Web Frontend", "Abrir Frontend Web"), action: #selector(openWeb), keyEquivalent: "w")
        webItem.target = self
        menu.addItem(webItem)

        let advisorItem = NSMenuItem(title: tr("Open Cleanup Advisor", "Abrir Consultor de Limpeza"), action: #selector(openAdvisor), keyEquivalent: "")
        advisorItem.target = self
        menu.addItem(advisorItem)

        let groupsItem = NSMenuItem(title: tr("Open Skill Groups", "Abrir Grupos de Skills"), action: #selector(openGroups), keyEquivalent: "")
        groupsItem.target = self
        menu.addItem(groupsItem)

        let tuiItem = NSMenuItem(title: tr("Open Terminal (TUI)", "Abrir Terminal (TUI)"), action: #selector(openTui), keyEquivalent: "t")
        tuiItem.target = self
        menu.addItem(tuiItem)

        menu.addItem(.separator())

        let syncItem = NSMenuItem(title: tr("Sync & Apply Now", "Sincronizar e Aplicar Agora"), action: #selector(syncNow), keyEquivalent: "s")
        syncItem.target = self
        menu.addItem(syncItem)

        let refItem = NSMenuItem(title: tr("Refresh", "Atualizar"), action: #selector(refresh), keyEquivalent: "r")
        refItem.target = self
        menu.addItem(refItem)

        let quitItem = NSMenuItem(title: tr("Quit", "Sair"), action: #selector(quitApp), keyEquivalent: "q")
        quitItem.target = self
        menu.addItem(quitItem)

        statusItem.menu = menu
    }

    @objc private func openWeb() {
        runBinary(args: ["open", "--path", "/"])
    }

    @objc private func openAdvisor() {
        runBinary(args: ["open", "--path", "/advisor"])
    }

    @objc private func openGroups() {
        runBinary(args: ["open", "--path", "/groups"])
    }

    @objc private func openTui() {
        let bin = binPath
        DispatchQueue.global(qos: .userInitiated).async {
            let proc = Process()
            if FileManager.default.fileExists(atPath: "/Applications/Ghostty.app") {
                proc.executableURL = URL(fileURLWithPath: "/usr/bin/open")
                proc.arguments = ["-a", "Ghostty", "--args", "-e", bin, "tui"]
            } else {
                proc.executableURL = URL(fileURLWithPath: "/usr/bin/osascript")
                let escaped = bin.replacingOccurrences(of: "\"", with: "\\\"")
                proc.arguments = [
                    "-e",
                    "tell application \"Terminal\" to do script \"'\(escaped)' tui\"",
                    "-e",
                    "tell application \"Terminal\" to activate"
                ]
            }
            try? proc.run()
        }
    }

    @objc private func syncNow() {
        if isSyncing { return }
        isSyncing = true
        rebuildMenu()
        runBinary(args: ["sync", "--apply"]) { [weak self] _, _ in
            DispatchQueue.main.async {
                self?.isSyncing = false
                self?.refresh()
            }
        }
    }

    @objc private func quitApp() {
        NSApplication.shared.terminate(nil)
    }
}

@main
enum SkillMeisterMain {
    static func main() {
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        let delegate = AppDelegate()
        app.delegate = delegate
        app.run()
    }
}
