/**
 * The Redis keys and scripts of signing in with a code (DeviceLinkService).
 * Every change of a link's state is one script, so two requests can't both
 * win. The scripts build keys from values they read: they need one Redis, not
 * a cluster, like the attempt counters.
 */

export const DEVICE_LINK_PREFIX = 'auth:device-link:';
/** sha256 of a link's secret or typed letters -> its id, or `used`. */
export const DEVICE_LINK_BY_PREFIX = 'auth:device-link-by:';
/** A session id -> its open link's id. */
export const DEVICE_LINK_OF_PREFIX = 'auth:device-link-of:';

/** A code nobody used. */
export const DEVICE_LINK_TTL_SECONDS = 5 * 60;
/** From the claim, to approve or refuse. */
export const DEVICE_LINK_CLAIMED_TTL_SECONDS = 2 * 60;
/** After approval (to redeem), and after it is done (to say so). */
export const DEVICE_LINK_AFTER_APPROVAL_TTL_SECONDS = 60;

export function deviceLinkKey(id: string): string {
  return `${DEVICE_LINK_PREFIX}${id}`;
}

/**
 * Close a link nobody signed in with: the device that claimed it reads
 * `refused` at its next poll, an approval it has not redeemed is gone, and an
 * unclaimed secret and letters stop working. `used` markers stay until they
 * expire.
 */
const CLOSE_LINK = `
local function close(key, id, link)
  if link.grantKey then
    local value = redis.call('GET', link.grantKey)
    if value then
      local grant = cjson.decode(value)
      if grant.status == 'claimed' or grant.status == 'approved' then
        grant.status = 'refused'
        grant.approvalNote = nil
        redis.call('SET', link.grantKey, cjson.encode(grant), 'KEEPTTL')
      end
    end
  end
  for _, by in ipairs({ link.secretKey, link.codeKey }) do
    if redis.call('GET', by) == id then redis.call('DEL', by) end
  end
  redis.call('DEL', key)
end
`;

/**
 * KEYS: the session's link pointer, the new link, its secret's key, its
 * letters' key. ARGV: the link, its id, TTL, DEVICE_LINK_PREFIX.
 * Replaces the session's open link. 0: the secret or letters are taken.
 */
export const START_DEVICE_LINK_SCRIPT = `
${CLOSE_LINK}
if redis.call('EXISTS', KEYS[3], KEYS[4]) > 0 then return 0 end
local old = redis.call('GET', KEYS[1])
if old then
  local key = ARGV[4] .. old
  local value = redis.call('GET', key)
  if value then
    local link = cjson.decode(value)
    if link.status == 'waiting' or link.status == 'scanned' then
      close(key, old, link)
    end
  end
end
redis.call('SET', KEYS[1], ARGV[2], 'EX', ARGV[3])
redis.call('SET', KEYS[2], ARGV[1], 'EX', ARGV[3])
redis.call('SET', KEYS[3], ARGV[2], 'EX', ARGV[3])
redis.call('SET', KEYS[4], ARGV[2], 'EX', ARGV[3])
return 1
`;

/**
 * KEYS: the presented secret's or letters' key, the new grant. ARGV:
 * DEVICE_LINK_PREFIX, DEVICE_LINK_OF_PREFIX, the device, the digits, the
 * grant, TTL, the device's note ('' for none). Returns `ok`, `used` or `expired`.
 */
export const CLAIM_DEVICE_LINK_SCRIPT = `
local id = redis.call('GET', KEYS[1])
if not id then return 'expired' end
if id == 'used' then return 'used' end
local key = ARGV[1] .. id
local value = redis.call('GET', key)
if not value then return 'expired' end
local link = cjson.decode(value)
if link.status ~= 'waiting' then return 'used' end
link.status = 'scanned'
link.device = cjson.decode(ARGV[3])
link.digits = ARGV[4]
link.grantKey = KEYS[2]
if ARGV[7] ~= '' then link.deviceNote = ARGV[7] end
redis.call('SET', key, cjson.encode(link), 'EX', ARGV[6])
redis.call('SET', link.secretKey, 'used', 'XX', 'KEEPTTL')
redis.call('SET', link.codeKey, 'used', 'XX', 'KEEPTTL')
local grant = cjson.decode(ARGV[5])
grant.linkId = id
redis.call('SET', KEYS[2], cjson.encode(grant), 'EX', ARGV[6])
local of = ARGV[2] .. link.sessionId
if redis.call('GET', of) == id then redis.call('EXPIRE', of, ARGV[6]) end
return 'ok'
`;

/**
 * KEYS: the link. ARGV: the approving session and user, its token's claims,
 * the time, TTL, DEVICE_LINK_OF_PREFIX, the link's id, the approver's note
 * ('' for none).
 * Returns `ok`, `missing` or `conflict` (not waiting for an approval).
 */
export const APPROVE_DEVICE_LINK_SCRIPT = `
local value = redis.call('GET', KEYS[1])
if not value then return 'missing' end
local link = cjson.decode(value)
if link.sessionId ~= ARGV[1] or link.userId ~= ARGV[2] then return 'missing' end
if link.status ~= 'scanned' then return 'conflict' end
local held = redis.call('GET', link.grantKey)
if not held then return 'missing' end
local grant = cjson.decode(held)
if grant.status ~= 'claimed' then return 'conflict' end
grant.status = 'approved'
grant.userId = ARGV[2]
grant.approverFamilyId = ARGV[1]
grant.approver = cjson.decode(ARGV[3])
grant.approvedAt = tonumber(ARGV[4])
if ARGV[8] ~= '' then grant.approvalNote = ARGV[8] end
redis.call('SET', link.grantKey, cjson.encode(grant), 'EX', ARGV[5])
link.status = 'approved'
redis.call('SET', KEYS[1], cjson.encode(link), 'EX', ARGV[5])
local of = ARGV[6] .. ARGV[1]
if redis.call('GET', of) == ARGV[7] then redis.call('EXPIRE', of, ARGV[5]) end
return 'ok'
`;

/**
 * KEYS: the link, the session's link pointer. ARGV: the session and user, the
 * link's id. Returns `ok`, `missing` or `conflict` (redeemed already: the
 * redeem script takes the grant, so one of the two wins).
 */
export const REFUSE_DEVICE_LINK_SCRIPT = `
${CLOSE_LINK}
local value = redis.call('GET', KEYS[1])
if not value then return 'missing' end
local link = cjson.decode(value)
if link.sessionId ~= ARGV[1] or link.userId ~= ARGV[2] then return 'missing' end
if link.status == 'done' then return 'conflict' end
if link.status == 'approved' and redis.call('EXISTS', link.grantKey) == 0 then
  return 'conflict'
end
close(KEYS[1], ARGV[3], link)
if redis.call('GET', KEYS[2]) == ARGV[3] then redis.call('DEL', KEYS[2]) end
return 'ok'
`;

/** KEYS: the link. ARGV: TTL. The approved device redeemed its grant. */
export const MARK_DEVICE_LINK_DONE_SCRIPT = `
local value = redis.call('GET', KEYS[1])
if not value then return 0 end
local link = cjson.decode(value)
if link.status ~= 'approved' then return 0 end
link.status = 'done'
link.deviceNote = nil
redis.call('SET', KEYS[1], cjson.encode(link), 'EX', ARGV[1])
return 1
`;
