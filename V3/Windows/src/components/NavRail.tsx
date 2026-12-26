import { Download, History, Home, Settings } from "lucide-react";
import grabberLogo from "../assets/grabber-logo.png";

export type NavTab = "home" | "downloads" | "history" | "settings";

interface NavRailProps {
  activeTab: NavTab;
  onSelect: (tab: NavTab) => void;
  activeDownloadsCount: number;
  uiMode: "simple" | "advanced";
}

export function NavRail({
  activeTab,
  onSelect,
  activeDownloadsCount,
  uiMode,
}: NavRailProps) {
  const items: Array<{
    id: NavTab;
    label: string;
    icon: typeof Home;
    badge?: number;
  }> = [
    { id: "home", label: "Home", icon: Home },
    {
      id: "downloads",
      label: "Downloads",
      icon: Download,
      badge: activeDownloadsCount > 0 ? activeDownloadsCount : undefined,
    },
    { id: "history", label: "History", icon: History },
    { id: "settings", label: "Settings", icon: Settings },
  ];

  return (
    <aside className="nav-rail" aria-label="Main navigation">
      <div>
        <div className="nav-brand">
          <img
            src={grabberLogo}
            alt=""
            className="nav-brand-logo"
            width={28}
            height={28}
          />
          <span className="nav-brand-name">Grabber</span>
        </div>

        <nav className="nav-list">
          {items.map((item) => {
            const Icon = item.icon;
            const active = activeTab === item.id;
            return (
              <button
                key={item.id}
                type="button"
                className={`nav-item ${active ? "active" : ""}`}
                onClick={() => onSelect(item.id)}
                aria-current={active ? "page" : undefined}
                aria-label={item.label}
                title={item.label}
              >
                <Icon size={18} strokeWidth={1.8} aria-hidden="true" />
                <span className="nav-label">{item.label}</span>
                {item.badge !== undefined && (
                  <span className="nav-badge" aria-label={`${item.badge} active`}>
                    {item.badge}
                  </span>
                )}
              </button>
            );
          })}
        </nav>
      </div>

      <div className="nav-footer">
        {uiMode === "advanced" ? "Advanced mode" : "Simple mode"}
      </div>
    </aside>
  );
}
