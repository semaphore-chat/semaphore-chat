export class TokenResponseDto {
  token: string;
  url?: string;
  identity: string;
  roomId: string;
  expiresAt?: Date;
  /**
   * The server has the soundboard play endpoint and events. Always true;
   * missing means an older server.
   */
  soundEvents?: boolean;
}
