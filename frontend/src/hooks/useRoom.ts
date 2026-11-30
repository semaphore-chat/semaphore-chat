import { useContext } from "react";
import { RoomContext } from "../contexts/RoomContextDef";

export const useRoom = () => {
  const context = useContext(RoomContext);
  if (!context) {
    throw new Error("useRoom must be used within a RoomProvider");
  }
  return context;
};

/**
 * The room, or null outside a RoomProvider. For hooks shared by surfaces that
 * also render standalone (the Lounge's stage stories and tests, a room menu on
 * a page without a call).
 */
export const useOptionalRoom = () => useContext(RoomContext);
