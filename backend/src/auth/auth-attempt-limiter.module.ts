import { Module } from '@nestjs/common';
import { RedisModule } from '@/redis/redis.module';
import { AuthAttemptLimiter } from './auth-attempt-limiter.service';

@Module({
  imports: [RedisModule],
  providers: [AuthAttemptLimiter],
  exports: [AuthAttemptLimiter],
})
export class AuthAttemptLimiterModule {}
