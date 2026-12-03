// Rocket League trainer suite — public entry point (docs/EXPANSION_CONTRACT.md §4).

export { RlTrainerSuite } from './RlTrainerSuite';
export type { CalibrationConfig, RlTrainerSuiteProps, TuningSuggestion } from './types';
export { analyzeSpeedflip, simulateSpeedflip, SpeedflipDetector, suggestSpeedflipTuning } from './speedflipAnalyzer';
export type { FlipSide, SpeedflipGrade, SpeedflipReport, TrainerSample } from './speedflipAnalyzer';
export { analyzeCircularity, recommendCalibration, restStats } from './circularityMath';
export type { CalibrationRecommendation, CircularityReport, ReachCapture, RestStats } from './circularityMath';
