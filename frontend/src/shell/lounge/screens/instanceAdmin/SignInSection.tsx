/**
 * Instance admin > Sign-in (#287): the instance's own identity provider, and turning password sign-in off and on.
 * Owners only, as the server's `OwnerGuard`. The one place the interface says "OIDC": an admin needs the term to set
 * up their provider. The client secret is write-only and is never shown once saved.
 */
import { useRef, useState, type JSX } from 'react';
import { useNavigate } from 'react-router-dom';
import {
  Alert,
  Button,
  Icon,
  PasswordField,
  Stack,
  Switch,
  Text,
  TextField,
  useConfirmDestructive,
  useToasts,
} from '../../../../kit';
import type { OidcSettingsResponseDto } from '../../../../api-client/types.gen';
import {
  changesProviderSetup,
  draftFromOidcSettings,
  oidcDraftErrors,
  oidcSettingsChanges,
  useCheckProvider,
  useOidcSettings,
  useSaveOidcSettings,
  type OidcSettingsDraft,
} from '../../../../data/oidcSettings';
import { useDeviceLinkSignInSetting } from '../../../../data/adminSettings';
import { SIGN_IN_METHODS_PATH } from '../../../../data/signInMethods';
import type { AdminSignInRights } from '../../../../data/instanceAdmin';
import { copyToClipboard } from '../../../../utils/clipboard';
import { getErrorMessage } from '../../../../utils/format';
import { logger } from '../../../../utils/logger';
import { useSettingsChrome, useSettingsFooter } from '../../screen';
import { SettingsGroup } from '../settings/parts';
import { AdminHeading, LoadError, LoadingRows } from './parts';

const DESCRIPTION = 'Let people sign in with your own identity provider, using OpenID Connect (OIDC).';

const COMMANDS = [
  'docker compose exec backend semaphore-admin enable-password-login',
  'kubectl exec deploy/<backend> -- semaphore-admin enable-password-login',
];

const accounts = (count: number) => `${count} ${count === 1 ? 'account has' : 'accounts have'} no password`;

/** A line to be copied exactly: the text, and a button. */
function CopyLine({ text, label }: { text: string; label: string }): JSX.Element {
  const toasts = useToasts();
  const copy = async () => {
    try {
      await copyToClipboard(text);
      toasts.show({ id: 'sign-in-copy', tone: 'positive', message: `Copied the ${label}` });
    } catch (error) {
      logger.error('Copying failed:', error);
      toasts.show({ id: 'sign-in-copy', tone: 'danger', message: `Couldn't copy the ${label}. Select it and copy it.` });
    }
  };
  return (
    <Stack gap="xs" align="start">
      {/* A long address has no spaces to wrap at. */}
      <div style={{ overflowWrap: 'anywhere' }}>
        <Text as="p" preserveSpaces>
          {text}
        </Text>
      </div>
      <Button variant="soft" size="sm" startIcon={<Icon name="Copy" size="sm" />} onClick={() => void copy()}>
        {`Copy ${label}`}
      </Button>
    </Stack>
  );
}

/** Its own setting, saved at once: it is not part of the provider's form. */
function CodeSignInSwitch(): JSX.Element | null {
  const toasts = useToasts();
  const { enabled, set, saving } = useDeviceLinkSignInSetting();
  if (enabled === undefined) return null;
  const change = async (next: boolean) => {
    try {
      await set(next);
      toasts.show({
        id: 'sign-in-settings',
        tone: 'positive',
        message: next ? 'Signing in with a code turned on' : 'Signing in with a code turned off',
      });
    } catch (error) {
      logger.error('Failed to change signing in with a code:', getErrorMessage(error, 'no message'));
      toasts.show({
        id: 'sign-in-settings',
        tone: 'danger',
        message: getErrorMessage(error, "Couldn't save the setting. Try again."),
      });
    }
  };
  return (
    <SettingsGroup title="Signing in with a code">
      <Switch
        label="Sign in with a code"
        description="People can sign in on a phone by scanning a code on a device where they're already signed in."
        checked={enabled}
        disabled={saving}
        onChange={(next) => void change(next)}
      />
    </SettingsGroup>
  );
}

export function SignInSection({ rights, onBack }: { rights: AdminSignInRights; onBack: () => void }): JSX.Element {
  const { settings, query } = useOidcSettings(rights.read);
  if (!rights.read) {
    return (
      <Stack gap="lg">
        <AdminHeading title="Sign-in" description="This page is for the instance owner." />
        <Alert severity="warning" title="You don't have access" action={{ label: 'Back to admin', onClick: onBack }}>
          Only an instance owner can change how people sign in.
        </Alert>
      </Stack>
    );
  }
  if (settings) return <SignInForm settings={settings} />;
  return (
    <Stack gap="lg">
      <AdminHeading title="Sign-in" description={DESCRIPTION} />
      {query.isError ? (
        <LoadError title="Sign-in settings" onRetry={() => void query.refetch()} />
      ) : (
        <LoadingRows label="Loading sign-in settings" rows={5} />
      )}
    </Stack>
  );
}

function SignInForm({ settings }: { settings: OidcSettingsResponseDto }): JSX.Element {
  const navigate = useNavigate();
  const toasts = useToasts();
  const { footerFlagged } = useSettingsChrome();
  const { save, saving } = useSaveOidcSettings();
  const { check, checking, result, error: checkError, clear } = useCheckProvider();
  const [base, setBase] = useState(settings);
  const [draft, setDraft] = useState(() => draftFromOidcSettings(settings));
  const [failure, setFailure] = useState<string | null>(null);
  // Held while a request runs, so a second press can't send a second one.
  const sending = useRef(false);

  const changes = oidcSettingsChanges(draft, base);
  const count = Object.keys(changes).length;
  // Newer settings replace an untouched draft; a draft being edited stays.
  if (settings !== base && count === 0) {
    setBase(settings);
    setDraft(draftFromOidcSettings(settings));
  }
  const errors = oidcDraftErrors(draft, base);
  const invalid = Object.keys(errors).length > 0;
  const update = (patch: Partial<OidcSettingsDraft>) => {
    setDraft((was) => ({ ...was, ...patch }));
    setFailure(null);
  };
  const newIssuer = base.issuerUrl !== '' && draft.issuerUrl.trim() !== base.issuerUrl;
  // With passwords off, a mistake in the provider's settings leaves only the server command.
  const needsConfirm = !settings.passwordSignIn && changesProviderSetup(changes);

  const reset = () => {
    setBase(settings);
    setDraft(draftFromOidcSettings(settings));
    setFailure(null);
    clear();
  };

  const store = async (confirmed: boolean) => {
    const saved = await save(confirmed ? { ...changes, confirmProviderChange: true } : changes);
    setBase(saved);
    setDraft(draftFromOidcSettings(saved));
    toasts.show({ id: 'sign-in-settings', tone: 'positive', message: 'Sign-in settings saved' });
  };

  const confirmChange = useConfirmDestructive({
    title: 'Change the provider while password sign-in is off?',
    description:
      'If the new settings are wrong, nobody can sign in. Stay signed in here until a provider sign-in has worked. Only the server command on this page turns passwords back on.',
    confirmLabel: 'Save the change',
    run: () => store(true),
    errorMessage: (error) => getErrorMessage(error, "Couldn't save the settings. Try again."),
  });

  const submit = async () => {
    if (sending.current || invalid) return;
    if (needsConfirm) {
      confirmChange.request();
      return;
    }
    sending.current = true;
    setFailure(null);
    try {
      await store(false);
    } catch (error) {
      logger.error('Failed to save the sign-in settings:', getErrorMessage(error, 'no message'));
      setFailure(getErrorMessage(error, "Couldn't save the settings. Try again."));
    } finally {
      sending.current = false;
    }
  };

  const footer = useSettingsFooter(
    count > 0 ? (
      <>
        <Text tone={failure !== null || invalid || footerFlagged ? 'danger' : 'secondary'}>
          {failure ??
            (invalid
              ? 'Fix the fields marked above.'
              : footerFlagged
                ? 'Careful — you have unsaved changes'
                : `${count} unsaved ${count === 1 ? 'change' : 'changes'}`)}
        </Text>
        <Button variant="ghost" onClick={reset} disabled={saving}>
          Reset
        </Button>
        <Button variant="primary" onClick={() => void submit()} loading={saving} disabled={invalid}>
          Save changes
        </Button>
      </>
    ) : null,
  );

  const turnOff = useConfirmDestructive({
    title: 'Turn off password sign-in?',
    description:
      'Nobody will be able to sign in or register with a username and password. People already signed in stay signed in. Someone whose account is not connected yet signs in with the provider and enters their password once to connect it. If the provider stops working, only the server command on this page turns passwords back on.',
    confirmLabel: 'Turn off password sign-in',
    run: async () => {
      await save({ passwordSignIn: false });
    },
    errorMessage: (error) => getErrorMessage(error, "Couldn't turn password sign-in off. Try again."),
    onDone: () => toasts.show({ id: 'sign-in-settings', tone: 'positive', message: 'Password sign-in turned off' }),
  });

  const turnOn = async () => {
    try {
      await save({ passwordSignIn: true });
      toasts.show({ id: 'sign-in-settings', tone: 'positive', message: 'Password sign-in turned on' });
    } catch (error) {
      logger.error('Failed to turn password sign-in on:', getErrorMessage(error, 'no message'));
      toasts.show({
        id: 'sign-in-settings',
        tone: 'danger',
        message: getErrorMessage(error, "Couldn't turn password sign-in on. Try again."),
      });
    }
  };

  let blocked: string | null = null;
  if (count > 0) blocked = 'Save or reset your changes first.';
  else if (!settings.enabled) blocked = 'Turn on sign-in with your provider and save it first.';
  else if (!settings.youAreLinked) blocked = 'Connect your own account to the provider first, so you are not locked out.';
  else if (settings.youHaveSignedInWithIt === false) {
    blocked = 'Sign in once with your provider first, then turn passwords off.';
  }

  return (
    <Stack gap="lg">
      <AdminHeading title="Sign-in" description={DESCRIPTION} />

      {settings.insecureHttpAllowed && (
        <Alert severity="warning" title="Unencrypted providers are allowed">
          OIDC_ALLOW_INSECURE_HTTP is on, so the client secret and tokens can travel unencrypted. It is for tests and
          closed networks only.
        </Alert>
      )}

      <SettingsGroup title="Provider">
        <Stack gap="md">
          <Switch
            label="Sign in with your provider"
            description="Shows the provider's button on the sign-in page."
            checked={draft.enabled}
            onChange={(enabled) => update({ enabled })}
          />
          {settings.clientSecretUnreadable && (
            <Alert severity="warning">
              The saved client secret can&apos;t be read, because the server&apos;s JWT_SECRET changed. Enter it again.
            </Alert>
          )}
          <TextField
            label="Issuer URL"
            type="url"
            value={draft.issuerUrl}
            onChange={(issuerUrl) => {
              update({ issuerUrl });
              clear();
            }}
            placeholder="https://auth.example.com"
            spellCheck={false}
          />
          {newIssuer && (
            <Alert severity="warning" title="Changing the issuer disconnects every account">
              {`People must connect their accounts again. ${accounts(settings.accountsWithoutPassword)} and ${settings.accountsWithoutPassword === 1 ? 'needs' : 'need'} one set to get back in. If the same provider only moved to a new address, run semaphore-admin move-issuer on the server instead.`}
            </Alert>
          )}
          <TextField
            label="Client ID"
            value={draft.clientId}
            onChange={(clientId) => update({ clientId })}
            autoComplete="off"
            spellCheck={false}
          />
          <PasswordField
            label="Client secret"
            value={draft.clientSecret}
            onChange={(clientSecret) => update({ clientSecret })}
            autoComplete="new-password"
            name="oidc-client-secret"
            error={errors.clientSecret}
            helper={settings.hasClientSecret ? 'A secret is saved. Leave this empty to keep it.' : undefined}
          />
          <TextField
            label="Scope"
            value={draft.scopes}
            onChange={(scopes) => update({ scopes })}
            error={errors.scopes}
            spellCheck={false}
          />
          <Stack gap="sm" direction="row" wrap>
            <Button
              variant="soft"
              onClick={() => check(draft.issuerUrl)}
              loading={checking}
              disabled={draft.issuerUrl.trim() === ''}
            >
              Check connection
            </Button>
          </Stack>
          {!checking && checkError !== null && checkError !== undefined && (
            <Alert severity="danger">{getErrorMessage(checkError, "Couldn't run the check. Try again.")}</Alert>
          )}
          {!checking && result?.ok === false && (
            <Alert severity="danger" title="The connection check failed">
              {result.error ?? 'The provider could not be reached.'}
            </Alert>
          )}
          {!checking && result?.ok && (
            <Alert severity="success" title="The provider answered">
              {`Issuer: ${result.issuer ?? draft.issuerUrl}. The client ID and secret are tried at the first sign-in.`}
            </Alert>
          )}
          {!checking && result?.ok && result.reportsAuthTime === false && (
            <Alert severity="info">
              This provider doesn&apos;t say when someone signed in, so approving an app can&apos;t be checked to be a fresh
              sign-in.
            </Alert>
          )}
        </Stack>
      </SettingsGroup>

      <SettingsGroup title="At your provider">
        <Stack gap="md">
          <TextField
            label="Public address of this server"
            type="url"
            value={draft.publicUrl}
            onChange={(publicUrl) => update({ publicUrl })}
            placeholder={window.location.origin}
            disabled={settings.publicUrlFromEnvironment}
            helper={
              settings.publicUrlFromEnvironment
                ? 'Set on the server with PUBLIC_APP_URL.'
                : 'The address people use to open this server.'
            }
            spellCheck={false}
          />
          <Stack gap="xs">
            <Text variant="name" as="p">
              Redirect URI
            </Text>
            {settings.redirectUri ? (
              <>
                <Text tone="secondary">Register this address at your provider.</Text>
                <CopyLine text={settings.redirectUri} label="redirect URI" />
              </>
            ) : (
              <Text tone="secondary">Save the public address to get it.</Text>
            )}
          </Stack>
        </Stack>
      </SettingsGroup>

      <SettingsGroup title="Signing in">
        <Stack gap="md">
          <TextField
            label="Button text"
            value={draft.buttonText}
            onChange={(buttonText) => update({ buttonText })}
            error={errors.buttonText}
            maxLength={80}
          />
          <Switch
            label="Auto register"
            description="Create an account for someone new who signs in with the provider. This works in every registration mode."
            checked={draft.autoRegister}
            onChange={(autoRegister) => update({ autoRegister })}
          />
          <Switch
            label="Auto launch"
            description="Start the provider sign-in as soon as the sign-in page opens. Open /#/login?autoLaunch=0 to stay on the page."
            checked={draft.autoLaunch}
            onChange={(autoLaunch) => update({ autoLaunch })}
          />
          <TextField
            label="Admin claim"
            value={draft.adminClaim}
            onChange={(adminClaim) => update({ adminClaim })}
            helper='Optional. A claim with the value "admin" gives the Instance Admin role, "user" takes it away. It never makes an owner.'
            spellCheck={false}
          />
        </Stack>
      </SettingsGroup>

      <SettingsGroup title="Password sign-in">
        <Stack gap="md">
          <Text as="p">
            {settings.passwordSignIn
              ? 'On: people can sign in with a username and password.'
              : 'Off: people can sign in only with your provider.'}
          </Text>
          {settings.passwordSignIn ? (
            <>
              {blocked !== null && <Text tone="secondary">{blocked}</Text>}
              <Stack gap="sm" direction="row" wrap>
                <Button variant="danger" onClick={turnOff.request} disabled={blocked !== null}>
                  Turn off password sign-in
                </Button>
                {count === 0 && settings.enabled && !settings.youAreLinked && (
                  <Button variant="soft" onClick={() => void navigate(SIGN_IN_METHODS_PATH)}>
                    Connect your account
                  </Button>
                )}
              </Stack>
            </>
          ) : (
            <Stack gap="sm" direction="row" wrap>
              <Button variant="primary" onClick={() => void turnOn()} loading={saving} disabled={count > 0}>
                Turn on password sign-in
              </Button>
            </Stack>
          )}
          <Text tone="secondary">
            If the provider stops working and nobody can sign in, run one of these on the server to turn passwords back
            on:
          </Text>
          {COMMANDS.map((command, index) => (
            <CopyLine key={command} text={command} label={index === 0 ? 'Docker command' : 'Kubernetes command'} />
          ))}
        </Stack>
      </SettingsGroup>
      <CodeSignInSwitch />
      {turnOff.dialog}
      {confirmChange.dialog}
      {footer}
    </Stack>
  );
}
