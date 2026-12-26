import type { ReactNode } from "react";

interface BannerProps {
  tone?: "info" | "warning" | "error" | "success";
  icon?: ReactNode;
  title: string;
  description?: string;
  actions?: ReactNode;
}

export function Banner({
  tone = "info",
  icon,
  title,
  description,
  actions,
}: BannerProps) {
  return (
    <div className={`banner banner-${tone}`} role={tone === "error" ? "alert" : "status"}>
      <div style={{ display: "flex", alignItems: "flex-start", gap: 10, minWidth: 0 }}>
        {icon && (
          <div style={{ flexShrink: 0, marginTop: 2, color: "inherit" }}>
            {icon}
          </div>
        )}
        <div style={{ minWidth: 0 }}>
          <div style={{ fontWeight: 600 }}>{title}</div>
          {description && (
            <div className="text-caption" style={{ color: "var(--text-primary)", opacity: 0.85, marginTop: 2 }}>
              {description}
            </div>
          )}
        </div>
      </div>
      {actions && (
        <div style={{ display: "flex", alignItems: "center", gap: 8, flexShrink: 0 }}>
          {actions}
        </div>
      )}
    </div>
  );
}
