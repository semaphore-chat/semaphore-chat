import {
  cleanDisplayName,
  suggestUsername,
  usableEmail,
} from './username-suggestion';

describe('suggestUsername', () => {
  it.each([
    [{ preferredUsername: 'Ada.Lovelace' }, 'ada-lovelace'],
    // Zitadel sends name@domain
    [{ preferredUsername: 'ada@example.com' }, 'ada'],
    [{ email: 'Grace+chat@example.com', name: 'x y' }, 'grace-chat'],
    [{ name: 'Émile Zola' }, 'mile-zola'],
    [{ preferredUsername: '!', email: 'bob@example.com' }, 'bob'],
    [{ preferredUsername: 'a'.repeat(40) }, 'a'.repeat(32)],
    [{ name: '李' }, ''],
    [{}, ''],
  ])('%j gives "%s"', (claims, expected) => {
    expect(suggestUsername(claims)).toBe(expected);
  });
});

describe('cleanDisplayName', () => {
  it('drops control and direction characters and cuts to 32', () => {
    expect(cleanDisplayName('  Ada‮\u0007 \n Lovelace ')).toBe('Ada Lovelace');
    expect(cleanDisplayName('é'.repeat(40))).toBe('é'.repeat(32));
    expect(cleanDisplayName('⁦‏')).toBeUndefined();
    expect(cleanDisplayName(undefined)).toBeUndefined();
  });
});

describe('usableEmail', () => {
  it('keeps only what looks like an address', () => {
    expect(usableEmail('a@example.com')).toBe('a@example.com');
    expect(usableEmail('not an address')).toBeUndefined();
    expect(usableEmail(undefined)).toBeUndefined();
  });
});
