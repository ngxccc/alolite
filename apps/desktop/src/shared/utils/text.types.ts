export interface MultiAvatarSlot {
  name: string;
  url: string;
}

export interface MultiAvatarData {
  totalMembers: number;
  slots: MultiAvatarSlot[];
}
