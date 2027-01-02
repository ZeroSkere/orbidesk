import { createContext, createElement, ReactNode, useContext, useEffect, useState } from "react";

export type Lang = "es" | "en";

const MESSAGES = {
  en: {
    "app.subtitle": "E2EE Remote",
    "nav.connect": "Connect",
    "nav.sessions": "Sessions",
    "nav.security": "Security",
    "nav.audit": "Audit Log",
    "sidebar.collapse": "Collapse sidebar",
    "sidebar.expand": "Expand sidebar",
    "sidebar.cloudReady": "Cloud E2EE Ready",
    "sidebar.lanReady": "LAN E2EE Ready",
    "sidebar.copyPeerId": "Copy your Peer ID",
    "sidebar.connectingEngine": "Connecting to local Orbidesk engine…",
    "sidebar.updateAvailable": "Update available",
    "sidebar.checkUpdates": "Check for updates",
    "sessions.emptyTitle": "No active remote sessions",
    "sessions.emptyDesc":
      "Enter a 9-digit Peer ID or pick a saved workstation from Connect to start an E2EE session.",
    "sessions.goToConnect": "Go to Connect",
  },
  es: {
    "app.subtitle": "Remoto E2EE",
    "nav.connect": "Conectar",
    "nav.sessions": "Sesiones",
    "nav.security": "Seguridad",
    "nav.audit": "Auditoría",
    "sidebar.collapse": "Contraer barra lateral",
    "sidebar.expand": "Expandir barra lateral",
    "sidebar.cloudReady": "Nube E2EE Lista",
    "sidebar.lanReady": "LAN E2EE Lista",
    "sidebar.copyPeerId": "Copiar tu Peer ID",
    "sidebar.connectingEngine": "Conectando con el motor local de Orbidesk…",
    "sidebar.updateAvailable": "Actualización disponible",
    "sidebar.checkUpdates": "Buscar actualizaciones",
    "sessions.emptyTitle": "Sin sesiones remotas activas",
    "sessions.emptyDesc":
      "Ingresa un Peer ID de 9 dígitos o elige un equipo guardado en Conectar para iniciar una sesión E2EE.",
    "sessions.goToConnect": "Ir a Conectar",
  },
} as const;

export type MessageKey = keyof typeof MESSAGES.en;

interface I18nContextValue {
  lang: Lang;
  setLang: (lang: Lang) => void;
  t: (key: MessageKey) => string;
}

const I18nContext = createContext<I18nContextValue>({
  lang: "es",
  setLang: () => {},
  t: (k) => MESSAGES.es[k],
});

function detectInitialLang(): Lang {
  const saved = localStorage.getItem("orbidesk.lang");
  if (saved === "es" || saved === "en") return saved;
  return navigator.language.toLowerCase().startsWith("es") ? "es" : "en";
}

export function I18nProvider({ children }: { children: ReactNode }) {
  const [lang, setLangState] = useState<Lang>(detectInitialLang);

  const setLang = (next: Lang) => {
    localStorage.setItem("orbidesk.lang", next);
    setLangState(next);
  };

  useEffect(() => {
    document.documentElement.lang = lang;
  }, [lang]);

  const t = (key: MessageKey): string => MESSAGES[lang][key] ?? MESSAGES.en[key];

  return createElement(I18nContext.Provider, { value: { lang, setLang, t } }, children);
}

export function useI18n() {
  return useContext(I18nContext);
}
