// @vitest-environment node
import { describe, it, expect } from 'vitest';
import { REVIEW_VIEWPORTS, VIEWPORTS, storyViewports, viewportsForStory } from '../../../../scripts/ui-review/lib/viewports.ts';

describe('storyViewports', () => {
  it('is null when the story sets no viewports', () => {
    expect(storyViewports(undefined)).toBeNull();
    expect(storyViewports({})).toBeNull();
    expect(storyViewports({ width: 'xsmall' })).toBeNull();
  });

  it("returns the story's own viewports, without duplicates", () => {
    expect(storyViewports({ viewports: ['phone'] })).toEqual(['phone']);
    expect(storyViewports({ viewports: ['phone', 'tablet', 'phone'] })).toEqual(['phone', 'tablet']);
  });

  it('rejects an empty list, a non-list and unknown viewport names', () => {
    expect(() => storyViewports({ viewports: [] })).toThrow(/non-empty list/);
    expect(() => storyViewports({ viewports: 'phone' })).toThrow(/non-empty list/);
    expect(() => storyViewports({ viewports: ['phone', 'mobile'] })).toThrow(/unknown viewport\(s\) "mobile"/);
  });
});

describe('viewportsForStory', () => {
  it('shoots phone, tablet and desktop by default', () => {
    expect(viewportsForStory('edge-nav-notifications--one')).toEqual(['phone', 'tablet', 'desktop']);
  });

  it('shoots "*keyboard*" stories only at phone-short', () => {
    expect(viewportsForStory('message-input--keyboard-open')).toEqual(['phone-short']);
  });

  it("uses the story's own viewports when it sets them, in the requested order", () => {
    expect(viewportsForStory('edge-nav-notifications--long-names-narrow320', REVIEW_VIEWPORTS, ['phone'])).toEqual(['phone']);
    expect(viewportsForStory('x--y', REVIEW_VIEWPORTS, ['desktop', 'phone'])).toEqual(['phone', 'desktop']);
    // Own viewports win over the keyboard rule.
    expect(viewportsForStory('message-input--keyboard-open', REVIEW_VIEWPORTS, ['phone-short', 'tablet'])).toEqual(['phone-short', 'tablet']);
  });

  it('shoots desktop-1280 / desktop-1920 only for stories that ask for them', () => {
    expect(viewportsForStory('x--y')).not.toContain('desktop-1920');
    expect(viewportsForStory('x--y', REVIEW_VIEWPORTS, ['desktop-1280', 'desktop', 'desktop-1920'])).toEqual([
      'desktop',
      'desktop-1280',
      'desktop-1920',
    ]);
    expect(storyViewports({ viewports: ['desktop-1920'] })).toEqual(['desktop-1920']);
  });

  it('has a 2560x1440 desktop, opt-in like the other wide widths', () => {
    expect(VIEWPORTS['desktop-2560']).toMatchObject({ width: 2560, height: 1440, isMobile: false });
    expect(viewportsForStory('x--y')).not.toContain('desktop-2560');
    expect(viewportsForStory('x--y', REVIEW_VIEWPORTS, ['desktop-1920', 'desktop-2560'])).toEqual([
      'desktop-1920',
      'desktop-2560',
    ]);
  });

  it('has a small phone and a sideways one, opt-in', () => {
    expect(viewportsForStory('x--y')).toEqual(['phone', 'tablet', 'desktop']);
    expect(viewportsForStory('x--y', REVIEW_VIEWPORTS, ['phone-landscape', 'phone-small'])).toEqual(['phone-small', 'phone-landscape']);
  });

  it('only returns requested viewports (the probe order, for instance)', () => {
    expect(viewportsForStory('x--y', ['desktop', 'tablet', 'phone', 'phone-short'], ['phone', 'tablet'])).toEqual(['tablet', 'phone']);
  });
});
