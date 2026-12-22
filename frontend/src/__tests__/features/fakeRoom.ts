/**
 * A stand-in for livekit-client's Room that keeps the mic publication as the
 * real one does: published or muted through setMicrophoneEnabled, and gone
 * before the Disconnected event.
 */
type Handler = (...args: unknown[]) => void;

export class FakeRoom {
  state = 'connecting';
  private handlers = new Map<string, Set<Handler>>();
  private mic: { isMuted: boolean } | null = null;
  private readonly connectImpl: () => Promise<void>;

  constructor(connectImpl: () => Promise<void>) {
    this.connectImpl = connectImpl;
  }

  private readonly isMicOn = () => !!this.mic && !this.mic.isMuted;

  localParticipant = Object.defineProperty(
    {
      identity: 'u1',
      permissions: undefined,
      trackPublications: new Map(),
      getTrackPublication: () => this.mic ?? undefined,
      setMicrophoneEnabled: async (enabled: boolean) => {
        if (enabled && !this.mic) {
          this.mic = { isMuted: false };
          this.emit('localTrackPublished', this.mic);
        } else if (this.mic && this.mic.isMuted === enabled) {
          this.mic.isMuted = !enabled;
          this.emit(enabled ? 'trackUnmuted' : 'trackMuted', this.mic);
        }
      },
    },
    'isMicrophoneEnabled',
    { get: () => this.isMicOn() },
  ) as unknown as {
    readonly isMicrophoneEnabled: boolean;
    setMicrophoneEnabled: (enabled: boolean) => Promise<void>;
  };

  on(event: string, handler: Handler) {
    const set = this.handlers.get(event) ?? new Set<Handler>();
    this.handlers.set(event, set.add(handler));
    return this;
  }

  off(event: string, handler: Handler) {
    this.handlers.get(event)?.delete(handler);
    return this;
  }

  emit(event: string, ...args: unknown[]) {
    this.handlers.get(event)?.forEach((handler) => handler(...args));
  }

  async connect() {
    await this.connectImpl();
    this.state = 'connected';
  }

  /** The connection is lost (no reason = not the user's doing). */
  drop(reason?: unknown) {
    const publication = this.mic;
    this.mic = null;
    if (publication) this.emit('localTrackUnpublished', publication);
    this.state = 'disconnected';
    this.emit('disconnected', reason);
  }

  async disconnect() {
    if (this.state !== 'disconnected') this.drop(1);
  }

  async switchActiveDevice() {}
  getActiveDevice() {
    return undefined;
  }
}

export function createFakeLivekit(rooms: FakeRoom[], connect: () => Promise<void>) {
  const names = ['Reconnecting', 'Reconnected', 'SignalConnected', 'Disconnected', 'MediaDevicesChanged',
    'ActiveDeviceChanged', 'TrackMuted', 'TrackUnmuted', 'LocalTrackPublished', 'LocalTrackUnpublished'];
  return {
    Room: class extends FakeRoom {
      constructor() {
        super(connect);
        rooms.push(this);
      }
    },
    RoomEvent: Object.fromEntries(names.map((n) => [n, n[0].toLowerCase() + n.slice(1)])),
    DisconnectReason: { CLIENT_INITIATED: 1 },
    CriticalTimers: {},
  };
}
