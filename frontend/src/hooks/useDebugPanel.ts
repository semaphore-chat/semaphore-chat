import { useQuery, useMutation } from "@tanstack/react-query";
import { getApiBaseUrl } from "../config/env";
import { fetchWithSession, type SessionRequestInit } from "../utils/authenticatedFetch";

interface DebugEmitDto {
  event: string;
  roomType: "channel" | "dmGroup" | "user" | "community" | "raw";
  roomId: string;
  payload: Record<string, unknown>;
}

interface DebugEmitResponse {
  success: boolean;
  room: string;
  event: string;
}

async function debugFetch<T>(path: string, options?: SessionRequestInit): Promise<T> {
  const res = await fetchWithSession(`${getApiBaseUrl()}/debug${path}`, {
    ...options,
    headers: {
      "Content-Type": "application/json",
      ...options?.headers,
    },
  });

  if (!res.ok) {
    throw new Error(`Debug API error: ${res.status}`);
  }

  return res.json();
}

export function useDebugStatus() {
  const { data, isLoading, isError } = useQuery({
    queryKey: ["debugStatus"],
    queryFn: () => debugFetch<{ enabled: boolean }>("/status"),
    retry: false,
  });

  return {
    isEnabled: !!data?.enabled,
    isLoading,
    isUnavailable: isError,
  };
}

export function useDebugEmit() {
  return useMutation({
    mutationFn: (dto: DebugEmitDto) =>
      debugFetch<DebugEmitResponse>("/emit", {
        method: "POST",
        body: JSON.stringify(dto),
      }),
  });
}
