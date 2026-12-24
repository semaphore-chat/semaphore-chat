export interface MarkAsReadPayload {
  lastReadMessageId: string;
  channelId?: string;
  directMessageGroupId?: string;
}

export interface ReadReceiptUpdatedPayload {
  channelId?: string;
  directMessageGroupId?: string;
  lastReadMessageId: string;
  lastReadAt: Date;
}
