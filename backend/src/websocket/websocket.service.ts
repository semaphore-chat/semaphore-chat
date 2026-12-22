import { Injectable, Logger, Optional } from '@nestjs/common';
import { ChannelMentionRedactionService } from '@/roles/channel-mention-redaction.service';
import { Server } from 'socket.io';
import {
  ClientToServerEvents,
  ServerEvents,
  ServerToClientEvents,
  SessionTerminatedReason,
} from '@semaphore-chat/shared';
import { toWirePayload } from './websocket-wire.util';

type AppServer = Server<ClientToServerEvents, ServerToClientEvents>;

@Injectable()
export class WebsocketService {
  private readonly logger = new Logger(WebsocketService.name);
  private server: AppServer;

  constructor(
    @Optional()
    private readonly mentionRedaction?: ChannelMentionRedactionService,
  ) {}

  setServer(server: AppServer) {
    this.server = server;
  }

  /** Per-room emit chains, so a redacted (async) emit keeps its order. */
  private readonly pendingByRoom = new Map<string, Promise<void>>();

  /**
   * Emits to a room. A payload carrying #channel mentions is first run
   * through ChannelMentionRedactionService for the room's audience (async);
   * later emits to the same room wait behind it, so order is preserved.
   */
  sendToRoom<E extends keyof ServerToClientEvents>(
    room: string,
    event: E,
    ...args: Parameters<ServerToClientEvents[E]>
  ): boolean {
    const needsRedaction =
      !!this.mentionRedaction &&
      args.some((arg) =>
        ChannelMentionRedactionService.hasChannelMentions(arg),
      );
    const pending = this.pendingByRoom.get(room);
    if (!needsRedaction && !pending) return this.emitNow(room, event, ...args);

    const run = (pending ?? Promise.resolve())
      .then(async () => {
        let safeArgs = args;
        if (needsRedaction) {
          try {
            safeArgs = (await Promise.all(
              args.map((arg) => this.mentionRedaction!.forRoom(room, arg)),
            )) as typeof args;
          } catch (error) {
            // Never drop a live message: deliver it with every mention id
            // removed instead
            safeArgs = args.map((arg) =>
              ChannelMentionRedactionService.redactAll(toWirePayload(arg)),
            ) as typeof args;
            this.logger.error(
              `Mention redaction failed for "${event}" to room "${room}"; sent with all channel mention ids removed`,
              error,
            );
          }
        }
        this.emitNow(room, event, ...safeArgs);
      })
      .catch((error) =>
        this.logger.error(
          `Failed to send event "${event}" to room "${room}"`,
          error,
        ),
      );
    this.pendingByRoom.set(room, run);
    void run.finally(() => {
      if (this.pendingByRoom.get(room) === run) this.pendingByRoom.delete(room);
    });
    return true;
  }

  /**
   * Emits once to the union of several rooms: Socket.IO delivers one copy per
   * socket even when the socket is in more than one of them. No-op for an
   * empty list. Skips mention redaction, so only for payloads without
   * channel mentions (e.g. presence).
   */
  sendToRooms<E extends keyof ServerToClientEvents>(
    rooms: string[],
    event: E,
    ...args: Parameters<ServerToClientEvents[E]>
  ): boolean {
    if (rooms.length === 0) return false;
    if (!this.server) {
      this.logger.error(
        'Attempted to send to rooms before server was initialized',
      );
      return false;
    }

    try {
      const wireArgs = args.map((arg) => toWirePayload(arg)) as typeof args;
      this.server.to(rooms).emit(event, ...wireArgs);
      return true;
    } catch (error) {
      this.logger.error(
        `Failed to send event "${event}" to ${rooms.length} rooms`,
        error,
      );
      return false;
    }
  }

  private emitNow<E extends keyof ServerToClientEvents>(
    room: string,
    event: E,
    ...args: Parameters<ServerToClientEvents[E]>
  ): boolean {
    if (!this.server) {
      this.logger.error(
        'Attempted to send to room before server was initialized',
      );
      return false;
    }

    try {
      // Normalize to JSON wire form before handing off to the adapter — see
      // toWirePayload doc comment (fixes #440: notepack has no Date codec,
      // so raw Dates would otherwise arrive as `{}` on other replicas).
      const wireArgs = args.map((arg) => toWirePayload(arg)) as typeof args;
      this.server.to(room).emit(event, ...wireArgs);
      return true;
    } catch (error) {
      this.logger.error(
        `Failed to send event "${event}" to room "${room}"`,
        error,
      );
      return false;
    }
  }

  /**
   * Join all sockets in `sourceRoom` (one or several rooms) to the given rooms.
   * Typically sourceRoom is a userId (every user joins their own room on connect).
   */
  joinSocketsToRoom(
    sourceRoom: string | string[],
    rooms: string | string[],
  ): void {
    // An empty list of source rooms would mean every socket
    if (sourceRoom.length === 0) return;
    if (!this.server) {
      this.logger.error(
        'Attempted to join sockets before server was initialized',
      );
      return;
    }

    try {
      this.server.in(sourceRoom).socketsJoin(rooms);
    } catch (error) {
      this.logger.error(
        `Failed to join sockets in "${String(sourceRoom)}" to rooms`,
        error,
      );
    }
  }

  /**
   * Remove all sockets in `sourceRoom` from the given rooms.
   * Symmetric counterpart to `joinSocketsToRoom()`.
   */
  removeSocketsFromRoom(
    sourceRoom: string | string[],
    rooms: string | string[],
  ): void {
    // An empty list of source rooms would mean every socket
    if (sourceRoom.length === 0) return;
    if (!this.server) {
      this.logger.error(
        'Attempted to remove sockets before server was initialized',
      );
      return;
    }

    try {
      this.server.in(sourceRoom).socketsLeave(rooms);
    } catch (error) {
      this.logger.error(
        `Failed to remove sockets in "${String(sourceRoom)}" from rooms`,
        error,
      );
    }
  }

  /**
   * Drop the connection of every socket in `room`. The session stays: clients
   * reconnect and join their rooms afresh from the database.
   */
  disconnectSockets(room: string): void {
    if (!this.server) {
      this.logger.error(
        'Attempted to disconnect sockets before server was initialized',
      );
      return;
    }

    try {
      this.server.in(room).disconnectSockets(true);
    } catch (error) {
      this.logger.error(`Failed to disconnect sockets in "${room}"`, error);
    }
  }

  /**
   * End the session of every socket in `room`, on every instance: tell the
   * client why (SESSION_TERMINATED), then disconnect it. The event is written
   * before the close, so the client receives it first.
   */
  terminateSessionsInRoom(room: string, reason: SessionTerminatedReason): void {
    if (!this.server) {
      this.logger.error(
        'Attempted to disconnect sockets before server was initialized',
      );
      return;
    }

    try {
      this.server.to(room).emit(ServerEvents.SESSION_TERMINATED, { reason });
      this.server.in(room).disconnectSockets(true);
    } catch (error) {
      this.logger.error(`Failed to disconnect sockets in "${room}"`, error);
    }
  }

  sendToAll<E extends keyof ServerToClientEvents>(
    event: E,
    ...args: Parameters<ServerToClientEvents[E]>
  ): boolean {
    if (!this.server) {
      this.logger.error(
        'Attempted to send to all before server was initialized',
      );
      return false;
    }

    try {
      // Normalize to JSON wire form before handing off to the adapter — see
      // toWirePayload doc comment (fixes #440: notepack has no Date codec,
      // so raw Dates would otherwise arrive as `{}` on other replicas).
      const wireArgs = args.map((arg) => toWirePayload(arg)) as typeof args;
      this.server.emit(event, ...wireArgs);
      return true;
    } catch (error) {
      this.logger.error(
        `Failed to send event "${event}" to all clients`,
        error,
      );
      return false;
    }
  }
}
