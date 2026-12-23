import React, { useRef, useEffect, useCallback, useMemo, useState } from "react";
import type { Room } from "livekit-client";
import { useVoiceDispatch } from "./VoiceContext";
import { RoomContext, RoomContextType } from "./RoomContextDef";
import { getApiBaseUrl } from "../config/env";
import { getAccessToken } from "../utils/tokenService";
import { setUpdateDeferred } from "../utils/swUpdate";

interface RoomProviderProps {
  children: React.ReactNode;
}

export const RoomProvider: React.FC<RoomProviderProps> = ({ children }) => {
  const roomRef = useRef<Room | null>(null);
  // Use stateRef from dispatch context (stable, no re-renders from voice state changes)
  // instead of useVoice() which subscribes to ALL state changes and causes
  // cascading re-renders through every useRoom() consumer (12+ hooks).
  const { stateRef } = useVoiceDispatch();
  // Track the room object in state so context consumers re-render when the room changes
  const [room, setRoomState] = useState<Room | null>(null);

  // Handle page unload - notify backend before disconnect
  useEffect(() => {
    const handleBeforeUnload = () => {
      const token = getAccessToken();
      const baseUrl = getApiBaseUrl();
      const state = stateRef.current;
      const channelId = state.currentChannelId;

      // Use fetch with keepalive to ensure request completes during page unload.
      // Not fetchWithSession: the page is gone before a 401 could be answered,
      // and a refresh cut off mid-way could lose the rotated refresh token. With
      // an expired token, the participant_left webhook removes the presence.
      if (channelId) {
        fetch(`${baseUrl}/channels/${channelId}/voice-presence/leave`, {
          // The leave route is a POST; a DELETE here was a 404 on every unload, so the presence was never removed.
          method: "POST",
          keepalive: true,
          headers: {
            "Authorization": `Bearer ${token}`,
            "Content-Type": "application/json",
          },
        }).catch(() => {
          // Ignore errors during unload - best effort
        });
      }

      // A DM call has no leave route: LiveKit's participant_left webhook, after the disconnect below, removes the
      // presence.

      // Also disconnect LiveKit room immediately
      if (roomRef.current) {
        roomRef.current.disconnect();
      }
    };

    window.addEventListener("beforeunload", handleBeforeUnload);
    return () => {
      window.removeEventListener("beforeunload", handleBeforeUnload);
    };
  }, [stateRef]);

  // Clean up room when voice state transitions to disconnected.
  // Uses stateRef to check isConnected without subscribing to VoiceState context.
  // Runs when the room state variable changes (setRoom triggers setRoomState).
  // IMPORTANT: Must also check isConnecting to avoid disconnecting during the
  // connection window (room exists but SetConnected hasn't been dispatched yet).
  useEffect(() => {
    const state = stateRef.current;
    if (!state.isConnected && !state.isConnecting && roomRef.current) {
      roomRef.current.disconnect();
      roomRef.current = null;
      setRoomState(null);
    }
  }, [room, stateRef]);

  // Cleanup on unmount
  useEffect(() => {
    return () => {
      // No call outlives the signed-in screens (a session that ended): don't keep holding updates back.
      setUpdateDeferred(false);
      if (roomRef.current) {
        roomRef.current.disconnect();
        roomRef.current = null;
      }
    };
  }, []);

  const setRoom = useCallback((newRoom: Room | null) => {
    if (roomRef.current && roomRef.current !== newRoom) {
      roomRef.current.disconnect();
    }
    roomRef.current = newRoom;
    setRoomState(newRoom);
  }, []);

  const getRoom = useCallback(() => roomRef.current, []);

  const value = useMemo<RoomContextType>(() => ({
    room,
    setRoom,
    getRoom,
  }), [room, setRoom, getRoom]);

  return <RoomContext.Provider value={value}>{children}</RoomContext.Provider>;
};
