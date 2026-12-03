// Public interface of the Rocket League trainer suite (docs/EXPANSION_CONTRACT.md §4).

import type { Calibration, Profile, StickConfig, Vec2 } from '../../math/types';

/** The contract calls the Stage-1 calibration block `CalibrationConfig`; it is the shared `Calibration` schema. */
export type CalibrationConfig = Calibration;

export interface RlTrainerSuiteProps {
  profile: Profile;
  liveLeftRaw: Vec2;
  liveLeftOutput: Vec2;
  liveRightRaw: Vec2;
  liveTriggers: { left: number; right: number };
  pollRateHz: number;
  latencyUs: number;
  onApplyCalibration: (cal: CalibrationConfig, suggestedInnerDz?: number, suggestedOuterDz?: number) => void;
  onApplyStickPatch: (patch: Partial<StickConfig>) => void;
}

/** One-click tuning suggestion produced by the drills. */
export interface TuningSuggestion {
  id: string;
  label: string;
  detail: string;
  patch: Partial<StickConfig>;
}
