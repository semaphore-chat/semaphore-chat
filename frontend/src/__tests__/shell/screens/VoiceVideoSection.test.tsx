/**
 * Settings > Voice & video (`VoiceVideoSection`): nothing opens a device on mount; the microphone test asks for audio
 * only while it runs and stops on toggle-off and unmount; in a call the meter reads the published microphone and
 * captures nothing; the camera preview asks for video only while its switch is on; every preference is saved
 * through the voice settings store; and the push-to-talk recorder takes a key, Escape cancelling.
 */
import type { JSX, ReactNode } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi, type Mock } from 'vitest';
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { MemoryRouter, Route, Routes, useLocation, useParams } from 'react-router-dom';
import { renderWithKit } from '../../test-utils/renderWithKit';

const voice = vi.hoisted(() => ({
  state: {} as Record<string, unknown>,
  actions: {
    switchAudioInputDevice: vi.fn(async () => undefined),
    switchAudioOutputDevice: vi.fn(async () => undefined),
    switchVideoInputDevice: vi.fn(async () => undefined),
  },
}));
const live = vi.hoisted(() => ({ active: false, value: 0 }));

vi.mock('../../../hooks/useVoiceConnection', () => ({ useVoiceConnection: () => voice }));
vi.mock('../../../data/micLevel', () => ({
  useMicLevel: (active: boolean) => {
    live.active = active;
    return live.value;
  },
}));
vi.mock('../../../utils/logger', () => ({
  logger: { dev: vi.fn(), info: vi.fn(), warn: vi.fn(), error: vi.fn(), debug: vi.fn() },
}));
// The screen's own chrome: only the section is under test here (as in UserSettings.test).
vi.mock('../../../data/privacySettings', () => ({ usePrivacySettings: () => ({ supported: true }) }));
vi.mock('../../../data/callSlot', () => ({ useCallSlotShown: () => false }));
vi.mock('../../../shell/lounge/pieces/ShellDock', () => ({ ShellDockConnected: () => null }));
vi.mock('../../../shell/lounge/pieces/community/UserCard', () => ({ UserCardConnected: () => null }));
vi.mock('../../../shell/lounge/pieces/call/ShellCall', () => ({ ShellCall: () => null }));
vi.mock('../../../shell/lounge/pieces/AllCommunitiesSheet', () => ({ AllCommunitiesSheetConnected: () => null }));
vi.mock('../../../shell/lounge/pieces/signOutConfirm', () => ({
  SignOutConfirmHost: ({ children }: { children: ReactNode }) => <>{children}</>,
}));

import { VoiceVideoSection } from '../../../shell/lounge/screens/settings/VoiceVideoSection';
import { useVoiceSettings, VOICE_SETTINGS_KEY } from '../../../hooks/useVoiceSettings';
import { SettingsFrame } from '../../../shell/lounge/frame/SettingsFrame';
import { userSettingsSectionScreen } from '../../../shell/lounge/screens/UserSettingsScreen';
import { mockViewport, WIDTH } from '../../kit/layout/matchMedia';

interface Track {
  kind: 'audio' | 'video';
  stop: Mock;
}

const MIC = { deviceId: 'mic-1', kind: 'audioinput', label: 'Fake Audio Input 1', groupId: 'g' } as MediaDeviceInfo;
const SPEAKERS = { deviceId: 'spk-1', kind: 'audiooutput', label: 'Fake Audio Output 1', groupId: 'g' } as MediaDeviceInfo;
const CAMERA = { deviceId: 'cam-1', kind: 'videoinput', label: 'Fake Video Input 1', groupId: 'g' } as MediaDeviceInfo;

function capture(...tracks: Track[]): MediaStream {
  return { getTracks: () => tracks } as unknown as MediaStream;
}

class FakeMediaDevices extends EventTarget {
  audioTrack: Track = { kind: 'audio', stop: vi.fn() };
  videoTrack: Track = { kind: 'video', stop: vi.fn() };
  devices: MediaDeviceInfo[] = [MIC, SPEAKERS, CAMERA];
  enumerateDevices = vi.fn(async () => this.devices);
  getUserMedia = vi.fn(async (constraints: MediaStreamConstraints) =>
    constraints.video === undefined || constraints.video === false
      ? capture(this.audioTrack)
      : capture(this.videoTrack),
  );
}

let md: FakeMediaDevices;

beforeEach(() => {
  vi.clearAllMocks();
  localStorage.clear();
  live.active = false;
  live.value = 0;
  voice.state = {
    isConnected: false,
    room: null,
    selectedAudioInputId: null,
    selectedAudioOutputId: null,
    selectedVideoInputId: null,
  };
  md = new FakeMediaDevices();
  Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: md });
  Object.defineProperty(HTMLMediaElement.prototype, 'setSinkId', { configurable: true, value: undefined });
});

afterEach(() => {
  Object.defineProperty(navigator, 'mediaDevices', { configurable: true, value: undefined });
});

const saved = () => JSON.parse(localStorage.getItem(VOICE_SETTINGS_KEY) ?? '{}') as Record<string, unknown>;

describe('Voice & video settings', () => {
  it('opens neither the microphone nor the camera on mount', async () => {
    renderWithKit(<VoiceVideoSection />);
    await waitFor(() => expect(md.enumerateDevices).toHaveBeenCalled());
    expect(md.getUserMedia).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Test microphone' })).toBeInTheDocument();
  });

  it('the microphone test asks for audio only and stops its capture when turned off', async () => {
    const { user } = renderWithKit(<MemoryRouter><VoiceVideoSection /></MemoryRouter>);
    await user.click(await screen.findByRole('button', { name: 'Test microphone' }));
    await waitFor(() => expect(md.getUserMedia).toHaveBeenCalledTimes(1));
    expect(md.getUserMedia).toHaveBeenCalledWith({ audio: true, video: false });
    expect(await screen.findByRole('meter', { name: 'Microphone level' })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Stop microphone test' }));
    expect(md.audioTrack.stop).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('meter', { name: 'Microphone level' })).toBeNull();
  });

  it('the microphone test stops its capture on unmount', async () => {
    const { user, unmount } = renderWithKit(<VoiceVideoSection />);
    await user.click(await screen.findByRole('button', { name: 'Test microphone' }));
    await waitFor(() => expect(md.getUserMedia).toHaveBeenCalledTimes(1));
    unmount();
    expect(md.audioTrack.stop).toHaveBeenCalledTimes(1);
  });

  it('in a call the meter reads the published microphone and opens nothing', async () => {
    voice.state = {
      isConnected: true,
      room: {},
      selectedAudioInputId: 'mic-1',
      selectedAudioOutputId: null,
      selectedVideoInputId: null,
    };
    live.value = 57;
    localStorage.setItem(VOICE_SETTINGS_KEY, JSON.stringify({ voiceActivityThreshold: 30 }));
    renderWithKit(<VoiceVideoSection />);
    expect(await screen.findByRole('meter', { name: 'Microphone level' })).toHaveAttribute(
      'aria-valuetext',
      '57, sensitivity 30',
    );
    expect(live.active).toBe(true);
    expect(screen.queryByRole('button', { name: 'Test microphone' })).toBeNull();
    expect(md.getUserMedia).not.toHaveBeenCalled();
  });

  it('the camera preview opens video only while its switch is on, and stops when it goes off', async () => {
    const { user } = renderWithKit(<MemoryRouter><VoiceVideoSection /></MemoryRouter>);
    const preview = await screen.findByRole('switch', { name: 'Preview camera' });
    expect(md.getUserMedia).not.toHaveBeenCalled();

    await user.click(preview);
    await waitFor(() => expect(md.getUserMedia).toHaveBeenCalledWith({ audio: false, video: true }));
    expect(screen.getByRole('group', { name: 'Camera preview' })).toBeInTheDocument();
    expect(md.videoTrack.stop).not.toHaveBeenCalled();

    await user.click(preview);
    expect(md.videoTrack.stop).toHaveBeenCalledTimes(1);
  });

  it('the camera preview stops its capture on unmount', async () => {
    const { user, unmount } = renderWithKit(<VoiceVideoSection />);
    await user.click(await screen.findByRole('switch', { name: 'Preview camera' }));
    await waitFor(() => expect(md.getUserMedia).toHaveBeenCalledTimes(1));
    unmount();
    expect(md.videoTrack.stop).toHaveBeenCalledTimes(1);
  });

  it('saves every preference through the old page’s voice store', async () => {
    function ClassicProbe(): JSX.Element {
      const voiceSettings = useVoiceSettings();
      return (
        <p data-testid="classic">
          {voiceSettings.inputMode}|{voiceSettings.voiceActivityThreshold}|{String(voiceSettings.noiseSuppression)}|
          {voiceSettings.micQuality}
        </p>
      );
    }

    const { user, unmount } = renderWithKit(<VoiceVideoSection />);
    fireEvent.change(await screen.findByRole('slider', { name: 'Sensitivity' }), { target: { value: '60' } });
    await user.click(screen.getByRole('switch', { name: /Noise suppression/ }));
    await user.click(screen.getByRole('radio', { name: /Push to talk/ }));
    expect(saved()).toMatchObject({ inputMode: 'push_to_talk', voiceActivityThreshold: 40, noiseSuppression: false });

    // The voice settings hook, on its own, reads the same entry.
    unmount();
    renderWithKit(<ClassicProbe />);
    expect(screen.getByTestId('classic')).toHaveTextContent('push_to_talk|40|false|high');
  });

  it('records a push-to-talk key; Escape cancels without changing it', async () => {
    const { user } = renderWithKit(<MemoryRouter><VoiceVideoSection /></MemoryRouter>);
    await user.click(await screen.findByRole('radio', { name: /Push to talk/ }));
    await user.click(screen.getByRole('button', { name: 'Change key' }));
    expect(screen.getByText('Press a key to set it. Escape cancels.')).toBeInTheDocument();

    fireEvent.keyDown(window, { key: 'v', code: 'KeyV' });
    expect(await screen.findByText('V')).toBeInTheDocument();
    expect(saved()).toMatchObject({ pushToTalkKey: 'KeyV', pushToTalkKeyDisplay: 'V' });
    expect(screen.queryByText('Press a key to set it. Escape cancels.')).toBeNull();

    await user.click(screen.getByRole('button', { name: 'Change key' }));
    fireEvent.keyDown(window, { key: 'Escape', code: 'Escape' });
    expect(screen.queryByText('Press a key to set it. Escape cancels.')).toBeNull();
    expect(screen.getByText('V')).toBeInTheDocument();
    expect(saved()).toMatchObject({ pushToTalkKey: 'KeyV' });
  });
});

/** The real screen (nav and section) at `/settings/voice`, with a probe for the path it ends on. */
function Where(): JSX.Element {
  return <p data-testid="where">{useLocation().pathname}</p>;
}

function SettingsAt(): JSX.Element {
  const params = useParams();
  const { pathname } = useLocation();
  return <SettingsFrame screen={userSettingsSectionScreen} params={params} resetKey={pathname} title={null} />;
}

function renderSettings() {
  return renderWithKit(
    <QueryClientProvider client={new QueryClient()}>
      <MemoryRouter initialEntries={['/settings/voice']}>
        <Routes>
          <Route path="/settings/:section" element={<SettingsAt />} />
          <Route path="*" element={null} />
        </Routes>
        <Where />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe('Voice & video settings: the push-to-talk recorder in the screen', () => {
  it('Escape cancels the recorder and leaves settings open', async () => {
    mockViewport(WIDTH.wide);
    const { user } = renderSettings();
    await user.click(await screen.findByRole('radio', { name: /Push to talk/ }));
    await user.click(screen.getByRole('button', { name: 'Change key' }));
    expect(screen.getByText('Press a key to set it. Escape cancels.')).toBeInTheDocument();

    fireEvent.keyDown(document.body, { key: 'Escape', code: 'Escape' });

    expect(screen.getByText('Hold this key to transmit; release it to stop.')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Voice & video' })).toBeInTheDocument();
    expect(screen.getByTestId('where')).toHaveTextContent('/settings/voice');
    expect(saved()).toMatchObject({ pushToTalkKey: 'Backquote' });
  });

  it('a key pressed while recording reaches no window listener', async () => {
    mockViewport(WIDTH.wide);
    const heard: string[] = [];
    const listener = (event: KeyboardEvent) => heard.push(event.key);
    window.addEventListener('keydown', listener);
    try {
      const { user } = renderSettings();
      await user.click(await screen.findByRole('radio', { name: /Push to talk/ }));
      await user.click(screen.getByRole('button', { name: 'Change key' }));

      fireEvent.keyDown(document.body, { key: 'v', code: 'KeyV' });

      expect(heard).toEqual([]);
      expect(await screen.findByText('V')).toBeInTheDocument();
      expect(saved()).toMatchObject({ pushToTalkKey: 'KeyV' });
    } finally {
      window.removeEventListener('keydown', listener);
    }
  });
});

describe('Play entrance sounds', () => {
  it('is on by default and saved on this device', async () => {
    const { user } = renderWithKit(<MemoryRouter><VoiceVideoSection /></MemoryRouter>);
    const toggle = screen.getByRole('switch', { name: 'Play entrance sounds' });
    expect(toggle).toBeChecked();
    await user.click(toggle);
    expect(toggle).not.toBeChecked();
    expect(JSON.parse(localStorage.getItem(VOICE_SETTINGS_KEY)!).entranceSoundsOn).toBe(false);
  });
});

describe('Soundboard volume', () => {
  it('is saved on this device', () => {
    renderWithKit(<MemoryRouter><VoiceVideoSection /></MemoryRouter>);
    fireEvent.keyDown(screen.getByRole('slider', { name: 'Soundboard volume' }), { key: 'ArrowLeft' });
    expect(JSON.parse(localStorage.getItem(VOICE_SETTINGS_KEY)!).soundboardVolume).toBeLessThan(100);
  });
});
