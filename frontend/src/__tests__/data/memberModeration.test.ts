import { describe, expect, it } from 'vitest';
import { moderationOptions, type ModerationFacts } from '../../data/memberModeration';

const ALL = ['KICK_USER', 'TIMEOUT_USER', 'BAN_USER'];
const facts = (over: Partial<ModerationFacts> = {}): ModerationFacts => ({
  isSelf: false,
  meIsOwner: false,
  myRoles: [{ position: 5, actions: ALL }],
  theirRoles: [{ position: 100 }],
  theyAreOwner: false,
  ...over,
});
const none = { kick: false, timeout: false, ban: false };

describe('moderationOptions', () => {
  it('a higher role with the permissions may do all three', () => {
    expect(moderationOptions(facts())).toEqual({ kick: true, timeout: true, ban: true });
  });

  it('only what the permissions say, across roles', () => {
    expect(moderationOptions(facts({ myRoles: [{ position: 100, actions: [] }, { position: 5, actions: ['TIMEOUT_USER'] }] }))).toEqual({
      ...none,
      timeout: true,
    });
  });

  it('never yourself, even as the owner', () => {
    expect(moderationOptions(facts({ isSelf: true, meIsOwner: true }))).toEqual(none);
  });

  it('never the same rank or a higher one, nor without a role of your own', () => {
    expect(moderationOptions(facts({ theirRoles: [{ position: 5 }] }))).toEqual(none);
    expect(moderationOptions(facts({ theirRoles: [{ position: 1 }, { position: 100 }] }))).toEqual(none);
    expect(moderationOptions(facts({ myRoles: [] }))).toEqual(none);
  });

  it('never the instance owner, unless you are one', () => {
    expect(moderationOptions(facts({ theyAreOwner: true }))).toEqual(none);
    expect(moderationOptions(facts({ meIsOwner: true, myRoles: [], theyAreOwner: true }))).toEqual({ kick: true, timeout: true, ban: true });
  });

  it('someone who is not a member can only be banned', () => {
    expect(moderationOptions(facts({ theirRoles: null }))).toEqual({ ...none, ban: true });
  });
});
