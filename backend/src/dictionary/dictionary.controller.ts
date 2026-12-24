import {
  Controller,
  Delete,
  Get,
  Param,
  Put,
  Request,
  UseGuards,
} from '@nestjs/common';
import { ApiOkResponse } from '@nestjs/swagger';
import { JwtAuthGuard } from '@/auth/jwt-auth.guard';
import { DictionaryService } from './dictionary.service';
import { DictionaryResponseDto } from './dto/dictionary-response.dto';
import { DictionaryWordParamDto } from './dto/dictionary-word-param.dto';
import { CheckedElsewhere } from '@/auth/checked-elsewhere.decorator';

/** The signed-in user's own spelling dictionary, synced to their devices. */
@Controller('dictionary')
@UseGuards(JwtAuthGuard)
export class DictionaryController {
  constructor(private readonly dictionaryService: DictionaryService) {}

  /** The current user's dictionary words. */
  @Get('words')
  @ApiOkResponse({ type: DictionaryResponseDto })
  @CheckedElsewhere('own user id only')
  async getWords(
    @Request() req: { user: { id: string } },
  ): Promise<DictionaryResponseDto> {
    return this.dictionaryService.getWords(req.user.id);
  }

  /** Add a word to the current user's dictionary. Adding it twice is the same as once. */
  @Put('words/:word')
  @ApiOkResponse({ type: DictionaryResponseDto })
  @CheckedElsewhere('own user id only')
  async addWord(
    @Request() req: { user: { id: string } },
    @Param() params: DictionaryWordParamDto,
  ): Promise<DictionaryResponseDto> {
    return this.dictionaryService.addWord(req.user.id, params.word);
  }

  /** Remove a word from the current user's dictionary. */
  @Delete('words/:word')
  @ApiOkResponse({ type: DictionaryResponseDto })
  @CheckedElsewhere('own user id only')
  async removeWord(
    @Request() req: { user: { id: string } },
    @Param() params: DictionaryWordParamDto,
  ): Promise<DictionaryResponseDto> {
    return this.dictionaryService.removeWord(req.user.id, params.word);
  }
}
