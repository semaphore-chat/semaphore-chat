/* eslint-disable react-refresh/only-export-components */
import React, { createContext, useContext, useState, useCallback, useLayoutEffect, useRef } from "react";
import { logger } from "../utils/logger";
import { publishNotice, registerNoticeRequester, type Notice, type NotificationSeverity } from "./noticeChannel";

interface NotificationContextType {
  showNotification: (message: string, severity?: NotificationSeverity) => void;
}

export const NotificationContext = createContext<NotificationContextType | undefined>(
  undefined
);

export const useNotification = () => {
  const context = useContext(NotificationContext);
  if (!context) {
    throw new Error(
      "useNotification must be used within a NotificationProvider"
    );
  }
  return context;
};

/**
 * The notification API, or undefined outside a NotificationProvider (call
 * effects that also run in isolated tests). Warns in development, so a frame
 * mounted outside the provider does not lose its notices quietly.
 */
export const useOptionalNotification = () => {
  const context = useContext(NotificationContext);
  if (!context && import.meta.env.DEV && import.meta.env.MODE !== "test") {
    logger.warn("[Notification] used outside a NotificationProvider: notices are dropped");
  }
  return context;
};

interface NotificationProviderProps {
  children: React.ReactNode;
}

/**
 * Owns the app's one transient notice (the latest wins) and publishes it (contexts/noticeChannel.ts).
 * The shell presents it as a kit toast; a notice asked for while no shell is on screen waits for one.
 */
export const NotificationProvider: React.FC<NotificationProviderProps> = ({
  children,
}) => {
  const [notice, setNotice] = useState<Notice | null>(null);
  const keyRef = useRef(0);

  useLayoutEffect(() => {
    publishNotice(notice, {
      dismiss: (key) => {
        if (key === keyRef.current) setNotice(null);
      },
    });
  }, [notice]);
  useLayoutEffect(() => () => publishNotice(null, null), []);

  const showNotification = useCallback(
    (message: string, severity: NotificationSeverity = "info") => {
      keyRef.current += 1;
      setNotice({ key: keyRef.current, message, severity });
    },
    []
  );
  useLayoutEffect(() => registerNoticeRequester(showNotification), [showNotification]);

  return (
    <NotificationContext.Provider value={{ showNotification }}>
      {children}
    </NotificationContext.Provider>
  );
};
